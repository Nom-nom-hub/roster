use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roster_core::*;
use rusqlite::Connection;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v013-tidy-{label}-{}-{}-{}",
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
    create_company_with_owner(&dir, "Acme Studio", "We design brands for small shops.", "Invoices and follow-ups", "Alex Rivera").unwrap();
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

async fn send_with_recipients(dir: &std::path::Path, channel: &str, text: &str) -> Vec<ChatEvent> {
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
        None,
    )
    .await;
    let copy = events.lock().unwrap().clone();
    copy
}

#[test]
fn channel_names_trim_rename_keeps_messages_delete_purges_and_last_channel_is_refused() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let conn = open_db(&dir).unwrap();

    let state = add_channel(&dir, "  Design  ").unwrap();
    let design = state.channels.iter().find(|c| c.name == "Design").unwrap().clone();
    assert_eq!(design.id, "ch-design");
    assert_eq!(add_channel(&dir, "   ").unwrap_err(), "Give the channel a name.");
    assert_eq!(
        add_channel(&dir, " design ").unwrap_err(),
        "A channel named \"design\" already exists."
    );

    insert_message(&conn, &design.id, "user", "Alex Rivera", None, "Design secret apple").unwrap();
    insert_message(&conn, &design.id, "hand", &mara.name, Some(mara.id), "Hand note banana").unwrap();
    let state = rename_channel(&dir, &design.id, "  Brand design  ").unwrap();
    let renamed = state.channels.iter().find(|c| c.id == design.id).unwrap();
    assert_eq!(renamed.name, "Brand design");
    assert_eq!(
        state.messages.iter().filter(|m| m.channel == design.id).count(),
        2,
        "rename keeps every message"
    );
    assert_eq!(
        rename_channel(&dir, &design.id, "   ").unwrap_err(),
        "Give the channel a name."
    );
    assert_eq!(
        rename_channel(&dir, &design.id, "general").unwrap_err(),
        "A channel named \"general\" already exists."
    );

    let state = delete_channel(&dir, &design.id).unwrap();
    assert!(!state.channels.iter().any(|c| c.id == design.id));
    assert!(state.messages.iter().all(|m| m.channel != design.id));
    assert!(
        state.audit.iter().all(|e| !(e.kind == "message" && e.ref_id == design.id)),
        "deleted chat messages leave the audit history view"
    );
    assert!(search_chat_messages(&dir, "Design secret").unwrap().is_empty());
    assert!(search_chat_messages(&dir, "Hand note banana").unwrap().is_empty());

    // Reload and a fresh connection keep the delete.
    let reopened = load_state(&dir).unwrap();
    assert!(!reopened.channels.iter().any(|c| c.id == design.id));
    assert!(reopened.messages.iter().all(|m| m.channel != design.id));
    assert!(reopened.audit.iter().all(|e| !(e.kind == "message" && e.ref_id == design.id)));

    // The last remaining channel cannot be deleted, in one plain line.
    assert_eq!(
        delete_channel(&dir, "general").unwrap_err(),
        "This is the last channel and cannot be deleted."
    );
    assert!(load_state(&dir).unwrap().channels.iter().any(|c| c.id == "general"));

    // With another channel present, general is still the protected main room.
    add_channel(&dir, "Ops").unwrap();
    assert_eq!(
        delete_channel(&dir, "general").unwrap_err(),
        "# general is the main room and cannot be deleted."
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clearing_a_direct_chat_keeps_hand_jobs_records_and_makes_no_model_call() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "sales", "").unwrap();
    let mara = state.hands[0].clone();
    let chat_id = format!("hand-{}", mara.id);
    let state = add_job(&dir, "Call Northwind", "Say hello", mara.id).unwrap();
    let job_id = state.jobs[0].id;
    let conn = open_db(&dir).unwrap();
    records::save_contact_conn(
        &conn,
        "Alex Rivera",
        Some(mara.id),
        None,
        Some("Dana Lee"),
        Some("Northwind"),
        Some("dana@example.com"),
        None,
        None,
        None,
        Some("Warm lead"),
    )
    .unwrap();
    insert_message(&conn, &chat_id, "user", "Alex Rivera", None, "Clear secret kiwi").unwrap();
    insert_message(&conn, &chat_id, "hand", &mara.name, Some(mara.id), "Reply secret kiwi").unwrap();
    let before = load_state(&dir).unwrap();
    let notes_before = before.notifications.len();
    let machines_before: Vec<(i64, String, String)> = before.machines.iter().map(|m| (m.hand_id, m.folder_name.clone(), m.path.clone())).collect();
    let audit_before = before.audit.iter().filter(|e| e.kind != "message").count();

    let (url, bodies) = spawn_mock(vec![text_reply("This model call must not happen.")]).await;
    point_at(&dir, url);

    let state = clear_chat(&dir, &chat_id).unwrap();
    assert!(state.messages.iter().all(|m| m.channel != chat_id), "the direct chat is empty");
    assert_eq!(state.hands.len(), 1, "the hand stays");
    assert_eq!(state.hands[0].id, mara.id);
    assert!(state.jobs.iter().any(|j| j.id == job_id), "jobs stay");
    assert_eq!(state.sales.contacts.len(), 1, "records stay");
    assert_eq!(state.sales.contacts[0].name, "Dana Lee");
    assert_eq!(state.notifications.len(), notes_before, "no inbox item is added");
    let machines_after: Vec<(i64, String, String)> = state.machines.iter().map(|m| (m.hand_id, m.folder_name.clone(), m.path.clone())).collect();
    assert_eq!(machines_after, machines_before, "folders and machines stay");
    assert!(
        state.audit.iter().all(|e| !(e.kind == "message" && e.ref_id == chat_id)),
        "cleared messages leave the history view"
    );
    assert_eq!(state.audit.iter().filter(|e| e.kind != "message").count(), audit_before, "jobs and records keep their history");
    assert!(search_chat_messages(&dir, "Clear secret kiwi").unwrap().is_empty());
    assert!(bodies.lock().unwrap().is_empty(), "clearing the chat must not call the model");

    let reopened: Connection = open_db(&dir).unwrap();
    assert!(list_messages(&reopened).unwrap().iter().all(|m| m.channel != chat_id));
    assert!(list_audit(&reopened).unwrap().iter().all(|e| !(e.kind == "message" && e.ref_id == chat_id)));
    let after_restart = load_state(&dir).unwrap();
    assert!(after_restart.messages.iter().all(|m| m.channel != chat_id));
    assert!(after_restart.notifications.len() == notes_before);
    assert!(after_restart.audit.iter().all(|e| !(e.kind == "message" && e.ref_id == chat_id)));
    assert!(after_restart.jobs.iter().any(|j| j.id == job_id));
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn clearing_mid_reply_keeps_job_work_but_the_chat_stays_clear() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let chat_id = format!("hand-{}", mara.id);
    let (url, bodies) = spawn_mock_delayed(vec![
        (500, tool_reply("add_job", &serde_json::json!({"title": "Mid-reply job"}))),
        (0, text_reply("The mid-reply job is on the board.")),
    ])
    .await;
    point_at(&dir, url);

    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let store = events.clone();
    let sink: EventSink = Arc::new(move |e| store.lock().unwrap().push(e));
    let folder = dir.clone();
    let channel = chat_id.clone();
    let send = tokio::spawn(async move {
        send_message(folder, channel, "Add the mid-reply job.".to_string(), "req-mid-clear".to_string(), sink, CancellationToken::new()).await;
    });
    for _ in 0..500 {
        if !bodies.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(!bodies.lock().unwrap().is_empty(), "the hand started its reply before clear");
    clear_chat(&dir, &chat_id).unwrap();
    send.await.unwrap();

    let state = load_state(&dir).unwrap();
    assert!(
        state.jobs.iter().any(|j| j.title == "Mid-reply job" && j.owner_id == mara.id),
        "the work the hand did mid-reply still lands in the job"
    );
    assert!(
        state.messages.iter().all(|m| m.channel != chat_id),
        "the reply must not come back into the cleared chat: {:?}",
        state.messages.iter().filter(|m| m.channel == chat_id).map(|m| &m.content).collect::<Vec<_>>()
    );
    assert!(
        state.audit.iter().all(|e| !(e.kind == "message" && e.ref_id == chat_id)),
        "no cleared message appears in the history view"
    );
    assert!(search_chat_messages(&dir, "mid-reply job is on the board").unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn deleting_a_direct_chat_entry_keeps_the_hand_and_does_not_recreate_it_on_reload() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let chat_id = format!("hand-{}", mara.id);
    let state = add_job(&dir, "Keep this job", "", mara.id).unwrap();
    let job_id = state.jobs[0].id;
    let conn = open_db(&dir).unwrap();
    insert_message(&conn, &chat_id, "user", "Alex Rivera", None, "Delete chat secret plum").unwrap();
    insert_message(&conn, &chat_id, "hand", &mara.name, Some(mara.id), "Reply secret plum").unwrap();
    let machines_before: Vec<(i64, String, String)> = load_state(&dir).unwrap().machines.iter().map(|m| (m.hand_id, m.folder_name.clone(), m.path.clone())).collect();

    let state = delete_chat(&dir, &chat_id).unwrap();
    assert!(!state.channels.iter().any(|c| c.id == chat_id), "the chat entry is gone");
    assert!(state.hands.iter().any(|h| h.id == mara.id), "the hand stays");
    assert!(state.jobs.iter().any(|j| j.id == job_id), "jobs stay");
    assert!(state.messages.iter().all(|m| m.channel != chat_id));
    assert!(search_chat_messages(&dir, "Delete chat secret plum").unwrap().is_empty());

    let after_restart = load_state(&dir).unwrap();
    assert!(!after_restart.channels.iter().any(|c| c.id == chat_id), "reload and service restart do not recreate the deleted chat");
    assert!(after_restart.hands.iter().any(|h| h.id == mara.id));
    assert!(after_restart.jobs.iter().any(|j| j.id == job_id));
    assert!(after_restart.messages.iter().all(|m| m.channel != chat_id));
    let machines_after: Vec<(i64, String, String)> = after_restart.machines.iter().map(|m| (m.hand_id, m.folder_name.clone(), m.path.clone())).collect();
    assert_eq!(machines_after, machines_before, "the hand folder stays");

    // A fresh direct chat can be opened again later, and the old messages stay gone.
    let fresh = start_hand_chat(&dir, mara.id).unwrap();
    assert!(fresh.channels.iter().any(|c| c.id == chat_id));
    assert!(fresh.messages.iter().all(|m| m.channel != chat_id));
    let _ = std::fs::remove_dir_all(&dir);
}
