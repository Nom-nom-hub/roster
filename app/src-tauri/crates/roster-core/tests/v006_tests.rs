use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roster_core::chat::{pick_responders_with, system_prompt_with_since};
use roster_core::*;
use rusqlite::Connection;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v006-{label}-{}-{}-{}",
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

fn new_company_owner(owner: &str) -> std::path::PathBuf {
    let dir = temp_dir("company");
    create_company_with_owner(
        &dir,
        "Acme Studio",
        "We design brands for small shops.",
        "Invoices and follow-ups",
        owner,
    )
    .unwrap();
    dir
}

fn new_company() -> std::path::PathBuf {
    new_company_owner("Alex Rivera")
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

#[allow(dead_code)]
fn tool_reply(name: &str, arguments: &serde_json::Value) -> Vec<String> {
    let args = arguments.to_string();
    vec![
        data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":name,"arguments":args}}]}}]})),
        "data: [DONE]\n\n".to_string(),
    ]
}

/// Mock server with a small delay before each response, so a test can send a
/// second owner message while a hand is still answering.
async fn spawn_mock_delayed(responses: Vec<(u64, Vec<String>)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    tokio::spawn(async move {
        for (delay_ms, parts) in responses {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let body = read_full_request(&mut socket).await;
            seen.lock().unwrap().push(body);
            if delay_ms > 0 {
                tokio::time::sleep(Duration::from_millis(delay_ms)).await;
            }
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

async fn spawn_mock(responses: Vec<Vec<String>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let delayed = responses.into_iter().map(|r| (0, r)).collect();
    spawn_mock_delayed(delayed).await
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

async fn send_with_recipients(dir: &std::path::Path, channel: &str, text: &str, recipients: Option<Vec<i64>>) -> Vec<ChatEvent> {
    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let store = events.clone();
    let sink: EventSink = Arc::new(move |e| store.lock().unwrap().push(e));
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
    let copy = events.lock().unwrap().clone();
    copy
}

/* --------------------------------------------- 1. steering while hands talk */

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_message_sent_mid_turn_is_read_at_the_next_step_and_answered_same_turn() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let (url, bodies) = spawn_mock_delayed(vec![
        (800, text_reply("First answer is ready.")),
        (0, text_reply("The second answer mentions bananas as asked.")),
    ])
    .await;
    point_at(&dir, url);

    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let store = events.clone();
    let sink: EventSink = Arc::new(move |e| store.lock().unwrap().push(e));
    let folder = dir.clone();
    let first = tokio::spawn(async move {
        send_message(
            folder,
            "general".to_string(),
            "Tell me about apples.".to_string(),
            "req-first".to_string(),
            sink,
            CancellationToken::new(),
        )
        .await;
    });

    // Wait until the first model step has truly started, then send another line
    // while that answer is still streaming.
    for _ in 0..400 {
        if !bodies.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!bodies.lock().unwrap().is_empty(), "the first model step must start before the mid-turn message");
    let second_events = send_with_recipients(&dir, "general", "Also mention bananas.", None).await;
    assert!(second_events.iter().any(|e| matches!(e, ChatEvent::Message { message, .. } if message.role == "user" && message.content == "Also mention bananas.")), "the mid-turn message is accepted at once");
    first.await.unwrap();

    let seen = bodies.lock().unwrap();
    assert!(seen.len() >= 2, "the hand must take another model step for the mid-turn message");
    assert!(seen[0].contains("Tell me about apples."));
    assert!(!seen[0].contains("Also mention bananas."), "first step started before the new message");
    assert!(seen[1].contains("Also mention bananas."), "the second step must read the message sent mid-turn");
    drop(seen);

    let state = load_state(&dir).unwrap();
    let hand_replies: Vec<&Message> = state.messages.iter().filter(|m| m.role == "hand").collect();
    assert_eq!(hand_replies.len(), 1, "one turn, one saved answer");
    assert!(hand_replies[0].content.contains("bananas"), "answer responds to the mid-turn message: {}", hand_replies[0].content);
    let user_msgs: Vec<&Message> = state.messages.iter().filter(|m| m.role == "user").collect();
    assert_eq!(user_msgs.len(), 2);
    assert!(mara.id > 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 2. several hands in one message */

#[test]
fn recipients_mentions_everyone_and_the_room_cap_work() {
    let dir = new_company();
    let mut hands: Vec<Hand> = Vec::new();
    for (i, name) in ["Mara Chen", "Theo Park", "June Lin", "Omar Diaz", "Pia Shah"].iter().enumerate() {
        let pos = ["chief-of-staff", "finance", "ops", "sales", "support"][i];
        let state = hire_hand(&dir, name, pos, "").unwrap();
        hands = state.hands;
    }
    assert_eq!(hands.len(), 5);

    // Pick two explicitly, in the order given.
    let picked = pick_responders_with(&hands, "general", "hello", Some(&[hands[2].id, hands[0].id]));
    assert_eq!(picked.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), vec!["June Lin", "Mara Chen"]);

    // The composer pick plus an @mention adds that hand too.
    let picked = pick_responders_with(&hands, "general", "ask @Theo Park", Some(&[hands[0].id]));
    assert_eq!(picked.iter().map(|h| h.name.as_str()).collect::<Vec<_>>(), vec!["Mara Chen", "Theo Park"]);

    // A plain message, @everyone and "everyone here" add the whole team (up to
    // the room cap of eight hands).
    let picked = pick_responders_with(&hands, "general", "hello", None);
    assert_eq!(picked.len(), hands.len());
    let picked = pick_responders_with(&hands, "general", "@everyone hello", None);
    assert_eq!(picked.len(), hands.len());
    let picked = pick_responders_with(&hands, "ch-design", "everyone here, please look", None);
    assert_eq!(picked.len(), hands.len());
    assert_eq!(picked[0].position, "chief-of-staff", "the chief answers first in a group call");

    // Explicit picks all five hands when they fit under the room cap.
    let all_ids: Vec<i64> = hands.iter().map(|h| h.id).collect();
    assert_eq!(pick_responders_with(&hands, "general", "hi", Some(&all_ids)).len(), hands.len());

    // A direct chat with one hand still goes to that hand only.
    let direct_id = format!("hand-{}", hands[1].id);
    let picked = pick_responders_with(&hands, &direct_id, "hello", Some(&all_ids));
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].name, "Theo Park");
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn several_addressed_hands_answer_in_order_in_the_same_channel() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo = state.hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    let (url, bodies) = spawn_mock(vec![text_reply("Mara here."), text_reply("Theo here.")]).await;
    point_at(&dir, url);

    let events = send_with_recipients(&dir, "general", "Quick check on the invoice.", Some(vec![mara.id, theo.id])).await;
    let starts: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            ChatEvent::TurnStart { hand_name, .. } => Some(hand_name.clone()),
            _ => None,
        })
        .collect();
    assert_eq!(starts, vec!["Mara Chen", "Theo Park"], "each hand answers in order with its own turn start");
    let seen = bodies.lock().unwrap();
    assert_eq!(seen.len(), 2);
    assert!(seen[1].contains("Mara here."), "the second hand sees the first reply in the same channel");
    drop(seen);
    let state = load_state(&dir).unwrap();
    let replies: Vec<String> = state.messages.iter().filter(|m| m.role == "hand").map(|m| m.content.clone()).collect();
    assert_eq!(replies, vec!["Mara here.", "Theo here."]);
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------------ 3. owner channels and chats */

#[test]
fn owner_channels_add_rename_reorder_delete_clear_and_direct_chats_work() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    assert!(state.channels.iter().any(|c| c.id == "general" && c.kind == "channel"));
    assert!(state.channels.iter().any(|c| c.id == format!("hand-{}", mara.id) && c.kind == "direct"));
    let conn = open_db(&dir).unwrap();

    // Add, rename, reorder.
    let state = add_channel(&dir, "Design").unwrap();
    let design = state.channels.iter().find(|c| c.name == "Design").unwrap().clone();
    assert_eq!(design.id, "ch-design");
    assert!(add_channel(&dir, "design").is_err(), "names must be unique");
    assert!(add_channel(&dir, "   ").is_err());
    let state = add_channel(&dir, "Clients").unwrap();
    let clients = state.channels.iter().find(|c| c.name == "Clients").unwrap().clone();
    let state = rename_channel(&dir, &design.id, "Brand design").unwrap();
    assert!(state.channels.iter().any(|c| c.id == design.id && c.name == "Brand design"));
    // Direct chats cannot be renamed or deleted.
    assert!(rename_channel(&dir, &format!("hand-{}", mara.id), "Nope").is_err());
    assert!(delete_channel(&dir, &format!("hand-{}", mara.id)).is_err());
    assert!(delete_channel(&dir, "general").is_err());

    let order: Vec<String> = vec![clients.id.clone(), "general".to_string(), design.id.clone(), format!("hand-{}", mara.id)];
    let state = reorder_channels(&dir, &order).unwrap();
    let ids: Vec<&str> = state.channels.iter().map(|c| c.id.as_str()).collect();
    assert_eq!(&ids[..4], &order.iter().map(|s| s.as_str()).collect::<Vec<_>>()[..]);

    // Messages in a channel are deleted with it; messages elsewhere stay.
    insert_message(&conn, &design.id, "user", "Alex Rivera", None, "Design note").unwrap();
    insert_message(&conn, "general", "user", "Alex Rivera", None, "General note").unwrap();
    let state = delete_channel(&dir, &design.id).unwrap();
    assert!(!state.channels.iter().any(|c| c.id == design.id));
    assert!(state.messages.iter().all(|m| m.channel != design.id), "deleting a channel deletes its messages");
    assert!(state.messages.iter().any(|m| m.content == "General note"), "other channels stay");
    assert!(delete_channel(&dir, &design.id).is_err());

    // Clear chat empties the visible messages and does not wake any hand.
    let state = clear_chat(&dir, "general").unwrap();
    assert!(state.messages.iter().all(|m| m.channel != "general"));
    assert!(state.messages.iter().all(|m| m.role != "hand"), "Clear chat must not wake a hand");
    assert!(clear_chat(&dir, "ch-missing").is_err());

    // start_direct_chat creates a real record the owner can read.
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo = state.hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    let out = tools::dispatch_tool(
        &conn,
        &mara,
        "start_direct_chat",
        &serde_json::json!({"hand": "Theo", "message": "Handoff: the invoice is yours now."}),
    )
    .unwrap();
    assert!(out.contains("Direct chat #dm-"), "unexpected: {out}");
    assert!(out.contains("owner can read"), "the tool reply repeats that the owner can read it: {out}");
    let dm_id = format!("dm-{}-{}", mara.id.min(theo.id), mara.id.max(theo.id));
    let state = load_state(&dir).unwrap();
    let dm = state.channels.iter().find(|c| c.id == dm_id).expect("hand-to-hand chat is a real channel");
    assert_eq!(dm.kind, "hand");
    assert!(dm.hand_ids.contains(&mara.id) && dm.hand_ids.contains(&theo.id));
    let record: Vec<&Message> = state.messages.iter().filter(|m| m.channel == dm_id).collect();
    assert_eq!(record.len(), 1);
    assert_eq!(record[0].author, "Mara Chen");
    assert!(record[0].content.contains("invoice is yours"));
    // Theo can read it back with list_channel; a hand cannot make a second record.
    let read = tools::dispatch_tool(&conn, &theo, "list_channel", &serde_json::json!({"channel": dm_id})).unwrap();
    assert!(read.contains("Handoff: the invoice is yours now."));
    let again = tools::dispatch_tool(&conn, &mara, "start_direct_chat", &serde_json::json!({"hand": "Theo"})).unwrap();
    assert!(again.contains("Direct chat #dm-"), "an existing chat is reused");
    assert_eq!(list_channels(&conn).unwrap().iter().filter(|c| c.id == dm_id).count(), 1);
    assert!(tools::dispatch_tool(&conn, &mara, "start_direct_chat", &serde_json::json!({"hand": "Mara"})).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_hand_can_only_ask_for_a_channel_and_the_owner_approval_creates_it() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let conn = open_db(&dir).unwrap();
    assert_eq!(ALL_TOOLS.len(), 56);
    assert_eq!(tools::TOOL_LINES.len(), 56);
    for name in ["set_waiting", "create_channel", "start_direct_chat", "draft_approval", "my_cards", "waiting_on_owner"] {
        assert!(ALL_TOOLS.contains(&name));
        let specs = tools::tool_specs(&ALL_TOOLS.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert!(specs.iter().any(|s| s["function"]["name"] == name), "missing spec for {name}");
    }
    let specs = tools::tool_specs(&ALL_TOOLS.iter().map(|s| s.to_string()).collect::<Vec<_>>());
    let chat_spec = specs.iter().find(|s| s["function"]["name"] == "start_direct_chat").unwrap();
    assert!(chat_spec["function"]["description"].as_str().unwrap().contains("owner can read"), "tool description must say the owner can read it");

    // Asking creates a pending card and no channel.
    let out = tools::dispatch_tool(
        &conn,
        &mara,
        "create_channel",
        &serde_json::json!({"name": "Supplier talks", "purpose": "Keep supplier questions in one place."}),
    )
    .unwrap();
    assert!(out.contains("waiting on the owner's card"), "unexpected: {out}");
    let state = load_state(&dir).unwrap();
    assert!(state.channels.iter().all(|c| c.name != "Supplier talks"), "no channel exists before approval");
    let card = state.approvals.iter().find(|a| a.kind == "channel").unwrap().clone();
    assert_eq!(card.status, "pending");
    assert_eq!(card.channel.as_ref().unwrap().name, "Supplier talks");
    assert_eq!(card.hand_id, Some(mara.id));

    // Discard creates nothing.
    let state = decide_approval(&dir, card.id, Decision::Discard, None, "Alex Rivera").unwrap();
    assert!(state.channels.iter().all(|c| c.name != "Supplier talks"));
    assert!(state.approvals.iter().find(|a| a.id == card.id).unwrap().has_update, "the hand is told its card was decided");

    // A second request approved creates the real channel and notifies the hand.
    let out = tools::dispatch_tool(&conn, &mara, "create_channel", &serde_json::json!({"name": "Supplier talks"})).unwrap();
    assert!(out.contains("Channel approval #"), "unexpected: {out}");
    let card = load_state(&dir).unwrap().approvals.iter().find(|a| a.kind == "channel" && a.status == "pending").unwrap().clone();
    let state = decide_approval(&dir, card.id, Decision::Approve, None, "Alex Rivera").unwrap();
    let made = state.channels.iter().find(|c| c.name == "Supplier talks").expect("approved channel exists");
    assert_eq!(made.kind, "channel");
    // The owner can post in the new channel; it is a real room for hands too.
    let hands = state.hands.clone();
    let picked = pick_responders_with(&hands, &made.id, "hello", None);
    assert_eq!(picked.len(), 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/* ---------------------------------------------------- 4. notifications */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn notifications_show_next_prompt_under_since_your_last_turn_and_clear_the_dot() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo = state.hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    let state = add_job(&dir, "Pay the invoice", "", mara.id).unwrap();
    let job_id = state.jobs[0].id;
    let conn = open_db(&dir).unwrap();

    // The owner changes status, owner and due date.
    let state = move_job(&dir, job_id, "doing").unwrap();
    assert!(state.jobs.iter().find(|j| j.id == job_id).unwrap().has_update, "owner sees a dot on the changed job");
    let mut patch = JobPatch::default();
    patch.owner_id = Some(theo.id);
    patch.due_date = Some("2026-02-01".to_string());
    let state = update_job(&dir, job_id, &patch).unwrap();
    // Both old and new owner get the news; no chat message is posted.
    assert!(!state.messages.iter().any(|m| m.content.contains("Since your last turn")));
    let notes = list_notifications(&conn).unwrap();
    assert!(notes.iter().any(|n| n.hand_id == mara.id && n.kind == "job" && n.line.contains("status changed from open to doing")));
    assert!(notes.iter().any(|n| n.hand_id == mara.id && n.line.contains("owner changed from Mara Chen to Theo Park")));
    assert!(notes.iter().any(|n| n.hand_id == theo.id && n.line.contains("due date changed from none to 2026-02-01")));

    // The hand's next turn gets one line under "Since your last turn", not a chat message.
    let (url, bodies) = spawn_mock(vec![text_reply("Noted the changes.")]).await;
    point_at(&dir, url);
    send_with_recipients(&dir, &format!("hand-{}", mara.id), "status?", None).await;
    let seen = bodies.lock().unwrap();
    assert!(seen.len() == 1);
    let req = &seen[0];
    assert!(req.contains("Since your last turn:"), "notification prompt heading missing");
    assert!(req.contains("status changed from open to doing"), "job status line missing from prompt");
    assert!(req.contains("owner changed from Mara Chen to Theo Park"), "owner change line missing from prompt");
    assert!(req.contains("due date changed from none to 2026-02-01"), "due date line missing from prompt");
    drop(seen);
    let state = load_state(&dir).unwrap();
    assert!(!state.messages.iter().any(|m| m.content.contains("status changed from open to doing")), "notifications never become chat messages");
    assert!(state.notifications.iter().filter(|n| n.hand_id == mara.id).all(|n| n.read), "consumed notifications are marked read");
    // Theo now owns the job and still has unread news, so the dot stays until he reads it too.
    assert!(state.jobs.iter().find(|j| j.id == job_id).unwrap().has_update);
    let (url, _) = spawn_mock(vec![text_reply("Got it.")]).await;
    point_at(&dir, url);
    send_with_recipients(&dir, &format!("hand-{}", theo.id), "what changed?", None).await;
    let state = load_state(&dir).unwrap();
    assert!(!state.jobs.iter().find(|j| j.id == job_id).unwrap().has_update, "the dot clears after every told hand has read its news");

    // A card the hand raised is decided: one line next turn and a dot on the card.
    let card = request_approval_conn(&conn, Some(theo.id), &theo.name, "message", "Reply to Northwind", Some("Northwind"), "We can deliver Friday.").unwrap();
    let state = decide_approval(&dir, card.id, Decision::Approve, None, "Alex Rivera").unwrap();
    assert!(state.approvals.iter().find(|a| a.id == card.id).unwrap().has_update, "owner sees a dot on the decided card");
    assert_eq!(state.messages.iter().filter(|m| m.content.contains("Reply to Northwind")).count(), 0);
    let (url, bodies) = spawn_mock(vec![text_reply("Thanks for the update.")]).await;
    point_at(&dir, url);
    send_with_recipients(&dir, &format!("hand-{}", theo.id), "anything for me?", None).await;
    let seen = bodies.lock().unwrap();
    assert!(seen[0].contains("Since your last turn:"));
    assert!(seen[0].contains("was approved by Alex Rivera"), "card decision line missing from prompt");
    drop(seen);
    let state = load_state(&dir).unwrap();
    assert!(!state.approvals.iter().find(|a| a.id == card.id).unwrap().has_update, "card dot clears after the hand reads it");

    // system_prompt_with_since renders the same heading for a direct check.
    let prompt = system_prompt_with_since(&dir, &mara, "general", &state.hands, false, &["Job #1 changed.".to_string()]);
    assert!(prompt.contains("Since your last turn:\n- Job #1 changed."));
    let _ = std::fs::remove_dir_all(&dir);
}

/* -------------------------------------------------- 5. job waiting state */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn waiting_state_records_who_clears_on_move_and_notifies_the_owner_hand() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let _state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let state = add_job(&dir, "Send the contract", "", mara.id).unwrap();
    let job_id = state.jobs[0].id;
    let fresh = add_job(&dir, "Fresh task", "", mara.id).unwrap().jobs[1].id;
    let conn = open_db(&dir).unwrap();
    // A non-waiting job cannot jump to waiting without saying who it waits on.
    assert!(tools::dispatch_tool(&conn, &mara, "move_job", &serde_json::json!({"job": fresh, "status": "waiting"})).is_err());
    assert!(tools::dispatch_tool(&conn, &mara, "edit_job", &serde_json::json!({"job": fresh, "status": "waiting"})).is_err());

    // set_waiting resolves a hand name and stores the real waiting state.
    let out = tools::dispatch_tool(&conn, &mara, "set_waiting", &serde_json::json!({"job": job_id, "waiting_on": "Theo"})).unwrap();
    assert!(out.contains("waiting on Theo Park"), "unexpected: {out}");
    let job = get_job(&conn, job_id).unwrap().unwrap();
    assert_eq!(job.status, "waiting");
    assert_eq!(job.waiting_on, "Theo Park");
    // External names are kept as typed.
    tools::dispatch_tool(&conn, &mara, "set_waiting", &serde_json::json!({"job": job_id, "waiting_on": "Northwind legal"})).unwrap();
    let job = get_job(&conn, job_id).unwrap().unwrap();
    assert_eq!(job.waiting_on, "Northwind legal");
    assert!(get_job(&conn, job_id).unwrap().unwrap().has_update);
    assert!(list_jobs(&conn).unwrap()[0].has_update);
    // The board tool text says who it waits on.
    let listed = tools::dispatch_tool(&conn, &mara, "list_board", &serde_json::json!({})).unwrap();
    assert!(listed.contains("waiting on Northwind legal"), "unexpected: {listed}");
    assert!(tools::dispatch_tool(&conn, &mara, "set_waiting", &serde_json::json!({"job": job_id, "waiting_on": " "})).is_err());

    // Status change notification is one line for the owner hand.
    let notes = unread_notifications_for_hand(&conn, mara.id).unwrap();
    assert!(notes.iter().any(|n| n.line.contains("is now waiting on Theo Park")));

    // Moving clears waiting_on; reopening keeps the truth.
    let moved = tools::dispatch_tool(&conn, &mara, "move_job", &serde_json::json!({"job": job_id, "status": "doing", "detail": "Sent for signature."})).unwrap();
    assert!(moved.contains("doing"));
    let job = get_job(&conn, job_id).unwrap().unwrap();
    assert_eq!(job.status, "doing");
    assert!(job.waiting_on.is_empty(), "moving clears the waiting state");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 6. archive restore + comments */

#[test]
fn archived_jobs_are_listed_and_restored_and_comments_keep_author_and_time() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let state = add_job(&dir, "Old job", "Old detail", mara.id).unwrap();
    let job_id = state.jobs[0].id;
    let state = add_job_comment(&dir, job_id, "Alex Rivera", "Owner note").unwrap();
    let comment = &state.jobs[0].comments[0];
    assert_eq!(comment.author, "Alex Rivera");
    assert!(comment.created_at > 0, "comment keeps its time");

    let state = archive_job(&dir, job_id, "No longer needed").unwrap();
    assert!(state.jobs.is_empty());
    assert_eq!(state.archived_jobs.len(), 1);
    assert_eq!(state.archived_jobs[0].id, job_id);
    assert_eq!(state.archived_jobs[0].archive_reason, "No longer needed");

    // Restore puts it back on the board with comments intact.
    let state = restore_job(&dir, job_id).unwrap();
    assert!(state.archived_jobs.is_empty());
    let back = state.jobs.iter().find(|j| j.id == job_id).unwrap();
    assert_eq!(back.title, "Old job");
    assert!(back.archive_reason.is_empty());
    assert_eq!(back.comments.len(), 1);
    assert_eq!(back.comments[0].author, "Alex Rivera");
    assert!(restore_job(&dir, job_id).is_err(), "restoring a job already on the board is refused");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn old_job_table_check_migrates_so_waiting_can_be_saved() {
    // A fresh company has the waiting state in its CHECK constraint.
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let job = add_job(&dir, "Check migration", "", mara.id).unwrap().jobs[0].clone();
    let conn: Connection = open_db(&dir).unwrap();
    set_waiting_conn(&conn, job.id, "a supplier").unwrap();
    drop(conn);
    let reopened = get_job(&open_db(&dir).unwrap(), job.id).unwrap().unwrap();
    assert_eq!(reopened.status, "waiting");
    assert_eq!(reopened.waiting_on, "a supplier");
    let _ = std::fs::remove_dir_all(&dir);
}
