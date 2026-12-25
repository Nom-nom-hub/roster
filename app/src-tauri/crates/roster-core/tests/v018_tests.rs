/*! v0.1.8 checks: setup exe checksum parsing and verification, update data
 * preservation, a company built by v0.0.15 opening in v0.1.8, and every
 * addressed room hand ending with a reply or one plain reason line. */

use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roster_core::chat::{
    FAILURE_LINE, MODEL_EMPTY_LINE, MODEL_UNREACHABLE_LINE, QUIET_REPLY_LINE,
};
use roster_core::update::{
    download_update_file_with_prefix, parse_release, sha256_for_asset, sha256_hex,
    verify_downloaded_update, UPDATE_MISMATCH_LINE,
};
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v018-{label}-{}-{}-{}",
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
        "Invoices and follow-ups",
        "Alex Rivera",
    )
    .unwrap();
    dir
}

fn point_at(dir: &std::path::Path, url: String) {
    let state = load_state(dir).unwrap();
    save_settings(
        dir,
        &SettingsInput {
            base_url: url,
            api_key: String::new(),
            model: if state.settings.model.trim().is_empty() {
                "house-model".to_string()
            } else {
                state.settings.model.clone()
            },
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

#[derive(Clone)]
struct MockReply {
    status: u16,
    text: String,
    delay_ms: u64,
}

impl MockReply {
    fn ok(text: &str) -> Self {
        MockReply {
            status: 200,
            text: text.to_string(),
            delay_ms: 0,
        }
    }
    fn fail(secret: &str) -> Self {
        MockReply {
            status: 500,
            text: secret.to_string(),
            delay_ms: 0,
        }
    }
}

#[derive(Default)]
struct MockLog {
    bodies: Vec<String>,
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
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            call += 1;
            let n = call;
            let pick = pick.clone();
            let seen = seen.clone();
            tokio::spawn(async move {
                let body = read_full_request(&mut socket).await;
                seen.lock().unwrap().bodies.push(body.clone());
                let reply = pick(&body, n);
                if reply.delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(reply.delay_ms)).await;
                }
                if reply.status != 200 {
                    let payload = serde_json::json!({
                        "error": { "message": reply.text, "type": "provider_secret_error" }
                    })
                    .to_string();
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
            });
        }
    });
    (format!("http://{addr}/v1"), log)
}

async fn send_with(
    dir: &std::path::Path,
    channel: &str,
    text: &str,
    recipients: Option<Vec<i64>>,
) -> Vec<ChatEvent> {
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
        format!("req-v018-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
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

/// A local release file server: `/release.json` and `/setup.exe`.
async fn spawn_release_server(release_json: String, setup_bytes: Vec<u8>) -> (String, u16) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let release_json = release_json.clone();
            let setup_bytes = setup_bytes.clone();
            tokio::spawn(async move {
                let request = read_full_request(&mut socket).await;
                let first = request.lines().next().unwrap_or("").to_string();
                let (content_type, body): (&str, Vec<u8>) = if first.contains("/release.json") {
                    ("application/json", release_json.into_bytes())
                } else if first.contains("/setup.exe") {
                    ("application/octet-stream", setup_bytes)
                } else {
                    ("text/plain", b"not found".to_vec())
                };
                let status = if first.contains("/release.json") || first.contains("/setup.exe") {
                    "200 OK"
                } else {
                    "404 Not Found"
                };
                let head = format!(
                    "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = socket.write_all(head.as_bytes()).await;
                let _ = socket.write_all(&body).await;
                let _ = socket.flush().await;
                let _ = socket.shutdown().await;
            });
        }
    });
    (addr.to_string(), addr.port())
}

fn setup_notes(setup_name: &str, msi_name: &str, setup_sha: &str, msi_sha: &str, zip_sha: &str) -> String {
    format!(
        "Roster v0.1.8 for Windows.\n\nv0.1.7 has no Windows setup file, so v0.1.8 is the first version the app can install by itself.\n\nSHA-256 ({setup_name}): {setup_sha}\nSHA-256 ({msi_name}): {msi_sha}\nSHA-256 (roster-windows.zip): {zip_sha}"
    )
}

fn release_json(tag: &str, body: &str, assets: Vec<(&str, &str)>) -> serde_json::Value {
    serde_json::json!({
        "tag_name": tag,
        "html_url": "https://github.com/Nom-nom-hub/roster/releases/tag/v0.1.8",
        "body": body,
        "assets": assets.into_iter().map(|(name, url)| serde_json::json!({
            "name": name,
            "browser_download_url": url,
        })).collect::<Vec<_>>(),
    })
}

/* ------------------------------------------- 1. checksum parsing */

#[test]
fn sha256_vectors_match_known_values() {
    assert_eq!(
        sha256_hex(b""),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        sha256_hex(b"abc"),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    assert_eq!(
        sha256_hex(b"The quick brown fox jumps over the lazy dog"),
        "d7a8fbb307d7809469ca9abcb0082e4f8d5651e46d3cdb762d02d0bf37c9e592"
    );
}

#[test]
fn v018_release_notes_give_the_setup_sha256() {
    let setup_sha = "a".repeat(64);
    let msi_sha = "b".repeat(64);
    let zip_sha = "c".repeat(64);
    let notes = setup_notes(
        "Roster_0.1.8_x64-setup.exe",
        "Roster_0.1.8_x64_en-US.msi",
        &setup_sha,
        &msi_sha,
        &zip_sha,
    );
    assert_eq!(
        sha256_for_asset(&notes, "Roster_0.1.8_x64-setup.exe").as_deref(),
        Some(setup_sha.as_str())
    );
    assert_eq!(
        sha256_for_asset(&notes, "Roster_0.1.8_x64_en-US.msi").as_deref(),
        Some(msi_sha.as_str())
    );
    assert_eq!(
        sha256_for_asset(&notes, "roster-windows.zip").as_deref(),
        Some(zip_sha.as_str())
    );

    let body = release_json(
        "v0.1.8",
        &notes,
        vec![
            (
                "Roster_0.1.8_x64-setup.exe",
                "https://github.com/Nom-nom-hub/roster/releases/download/v0.1.8/Roster_0.1.8_x64-setup.exe",
            ),
            (
                "Roster_0.1.8_x64_en-US.msi",
                "https://github.com/Nom-nom-hub/roster/releases/download/v0.1.8/Roster_0.1.8_x64_en-US.msi",
            ),
            (
                "roster-windows.zip",
                "https://github.com/Nom-nom-hub/roster/releases/download/v0.1.8/roster-windows.zip",
            ),
        ],
    );
    let from_old = parse_release("0.0.15", &body);
    assert_eq!(from_old.status, "available");
    assert_eq!(from_old.latest_version.as_deref(), Some("0.1.8"));
    assert_eq!(
        from_old.setup_name.as_deref(),
        Some("Roster_0.1.8_x64-setup.exe")
    );
    assert_eq!(from_old.setup_sha256.as_deref(), Some(setup_sha.as_str()));
    assert!(from_old.notes.unwrap().contains("v0.1.7 has no Windows setup file"));

    let from_017 = parse_release("0.1.7", &body);
    assert_eq!(from_017.status, "available");
    assert!(from_017.setup_sha256.is_some());
}

#[test]
fn a_release_without_a_setup_file_or_checksum_is_said_plainly() {
    let body = release_json(
        "v0.1.7",
        "Windows build for Roster v0.1.7.",
        vec![(
            "roster-windows.zip",
            "https://github.com/Nom-nom-hub/roster/releases/download/v0.1.7/roster-windows.zip",
        )],
    );
    let info = parse_release("0.0.15", &body);
    assert_eq!(info.status, "available");
    assert!(info.setup_url.is_none());
    assert!(info.setup_sha256.is_none());
    assert!(info.message.contains("no Windows setup file"));

    let no_sha_body = release_json(
        "v0.1.8",
        "Notes without checksums.",
        vec![(
            "Roster_0.1.8_x64-setup.exe",
            "https://github.com/Nom-nom-hub/roster/releases/download/v0.1.8/Roster_0.1.8_x64-setup.exe",
        )],
    );
    let no_sha = parse_release("0.1.7", &no_sha_body);
    assert!(no_sha.setup_url.is_some());
    assert!(no_sha.setup_sha256.is_none());
    assert!(no_sha.message.contains("no SHA-256"));
}

/* ------------------------------------------- 2. update download and data keep */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn update_from_v0015_checks_sha256_and_keeps_company_data_and_files() {
    let dir = new_company("update-keep");
    hire_hand(&dir, "Maya Chen", "chief-of-staff", "").unwrap();
    let state = load_state(&dir).unwrap();
    let maya = state.hands[0].clone();
    add_job(&dir, "Sort this week's client briefs", "Keep this job through the update.", maya.id).unwrap();
    let created = machines::ensure_machine(&dir, maya.id, "Owner").unwrap();
    let machine_path = PathBuf::from(&created.machines[0].path);
    std::fs::create_dir_all(&machine_path).unwrap();
    let note = machine_path.join("notes.md");
    std::fs::write(&note, "Real hand file that must survive an update.\n").unwrap();

    let before = load_state(&dir).unwrap();
    let setup_bytes: Vec<u8> = (0..4096).map(|i| (i % 251) as u8).collect();
    let setup_sha = sha256_hex(&setup_bytes);
    let setup_name = "Roster_0.1.8_x64-setup.exe";
    let notes = setup_notes(
        setup_name,
        "Roster_0.1.8_x64_en-US.msi",
        &setup_sha,
        &"b".repeat(64),
        &"c".repeat(64),
    );
    let (addr, _port) = spawn_release_server(String::new(), setup_bytes.clone()).await;
    let body = release_json(
        "v0.1.8",
        &notes,
        vec![(setup_name, &format!("http://{addr}/setup.exe"))],
    );
    let info = parse_release("0.0.15", &body);
    assert_eq!(info.status, "available");
    assert_eq!(info.setup_sha256.as_deref(), Some(setup_sha.as_str()));
    assert_eq!(info.setup_name.as_deref(), Some(setup_name));
    assert!(info.notes.unwrap().contains("v0.1.7 has no Windows setup file"));

    let download_dir = temp_dir("download");
    let setup_path = download_dir.join("roster-update-setup.exe");
    let prefix = format!("http://{addr}/");
    let bytes = download_update_file_with_prefix(&format!("http://{addr}/setup.exe"), &setup_path, &prefix)
        .await
        .unwrap();
    assert_eq!(bytes, setup_bytes.len() as u64);
    assert_eq!(std::fs::read(&setup_path).unwrap(), setup_bytes);
    verify_downloaded_update(&setup_path, &setup_sha).expect("matching checksum must pass");

    // A checksum mismatch deletes the download and never leaves a file to run.
    let bad_path = download_dir.join("bad-setup.exe");
    download_update_file_with_prefix(&format!("http://{addr}/setup.exe"), &bad_path, &prefix)
        .await
        .unwrap();
    let bad = verify_downloaded_update(&bad_path, &"0".repeat(64));
    assert_eq!(bad.unwrap_err(), UPDATE_MISMATCH_LINE);
    assert!(!bad_path.exists(), "a mismatched download is removed");
    assert!(UPDATE_MISMATCH_LINE.contains("did not match"));
    assert!(UPDATE_MISMATCH_LINE.contains("Nothing changed"));

    // The company data, hands, jobs, settings and hand file are untouched.
    let after = load_state(&dir).unwrap();
    assert_eq!(before, after, "the update flow must not change company data");
    assert_eq!(
        std::fs::read_to_string(&note).unwrap(),
        "Real hand file that must survive an update.\n"
    );
    assert_eq!(after.hands.len(), 1);
    assert_eq!(after.jobs.len(), 1);
    assert_eq!(after.jobs[0].title, "Sort this week's client briefs");
    assert_eq!(after.settings.model, before.settings.model);
}

/* ------------------------------------------- 3. old v0.0.15 company opens */

#[test]
fn company_from_v0015_opens_with_hands_jobs_files_and_settings_intact() {
    let dir = temp_dir("old-v0015");
    std::fs::create_dir_all(&dir).unwrap();
    let conn = rusqlite::Connection::open(dir.join("roster.db")).unwrap();
    conn.execute_batch(include_str!("fixtures/v015_company.sql")).unwrap();
    drop(conn);
    let file = dir.join("machines").join("acme").join("maya").join("notes.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    std::fs::write(&file, "Old hand file.\n").unwrap();

    let state = load_state(&dir).unwrap();
    assert_eq!(state.company.name, "Old Town Studio");
    assert_eq!(state.company.owner_name, "Alex Rivera");
    assert_eq!(state.hands.len(), 2);
    assert_eq!(state.hands[0].name, "Maya Chen");
    assert_eq!(state.hands[1].name, "Jon Bell");
    assert_eq!(state.jobs.len(), 2);
    assert_eq!(state.jobs[0].title, "Sort this week's client briefs");
    assert_eq!(state.jobs[0].status, "open");
    assert_eq!(state.jobs[1].title, "Sketch three logo options");
    assert_eq!(state.jobs[1].owner_name, "Jon Bell");
    assert_eq!(state.messages.len(), 2);
    assert!(state.messages.iter().any(|m| m.content == "Two jobs are open on the board."));
    assert_eq!(state.settings.model, "gpt-4o-mini");
    assert_eq!(state.settings.api_key, "sk-old-company");
    assert_eq!(state.settings.spend_cap_usd, 5.0);
    assert_eq!(state.settings.spent_usd, 0.25);
    assert!(state.rules.len() >= 2);
    assert!(state.rules.iter().any(|r| r.text.starts_with("Nothing leaves Roster")));
    assert!(state.channels.iter().any(|c| c.id == "general"));

    // Opening again is stable: the old data stays and the file stays on disk.
    let again = load_state(&dir).unwrap();
    assert_eq!(again.hands.len(), 2);
    assert_eq!(again.jobs.len(), 2);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "Old hand file.\n");
}

/* ------------------------------------------- 4. no silent room turns */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn every_addressed_room_hand_ends_with_a_reply_or_plain_reason_and_no_raw_error() {
    let dir = new_company("room-reasons");
    hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    hire_hand(&dir, "June Lin", "support", "").unwrap();
    let state = load_state(&dir).unwrap();
    let ids: Vec<i64> = state.hands.iter().map(|h| h.id).collect();
    let router: Arc<dyn Fn(&str, usize) -> MockReply + Send + Sync> = Arc::new(|body: &str, _n: usize| {
        if body.contains("You are Mara Chen") {
            MockReply::fail("provider-secret-mara: HTTP 500 upstream exploded")
        } else if body.contains("You are Theo Park") {
            MockReply::ok("I'll check the open invoices today.")
        } else {
            MockReply::fail("provider-secret-june: upstream unreachable")
        }
    });
    let (url, log) = spawn_model(router).await;
    point_at(&dir, url);
    let events = send_with(&dir, "general", "Hi everyone, how are things going?", Some(ids.clone())).await;

    let replies = hand_messages(&dir);
    for id in &ids {
        assert!(
            replies.iter().any(|m| m.hand_id == Some(*id)),
            "every addressed hand must end with a reply or a plain line: {replies:?}"
        );
    }
    let failing: Vec<&Message> = replies
        .iter()
        .filter(|m| m.content == MODEL_UNREACHABLE_LINE)
        .collect();
    assert_eq!(failing.len(), 2, "each failing hand gets its own plain line");
    assert!(!replies.iter().any(|m| m.content.trim().is_empty()), "no empty hand message");
    assert!(replies.iter().any(|m| m.content.contains("check the open invoices")));
    assert_eq!(
        replies.iter().filter(|m| m.content == FAILURE_LINE).count(),
        0,
        "model failures name the reason"
    );

    let seen = log.lock().unwrap();
    let mara_calls = seen.bodies.iter().filter(|b| b.contains("You are Mara Chen")).count();
    let june_calls = seen.bodies.iter().filter(|b| b.contains("You are June Lin")).count();
    let theo_calls = seen.bodies.iter().filter(|b| b.contains("You are Theo Park")).count();
    assert_eq!(mara_calls, 2, "a failed model call is retried once");
    assert_eq!(june_calls, 2, "a failed model call is retried once");
    assert_eq!(theo_calls, 1, "a good model call is not retried");
    drop(seen);

    let all_messages: String = replies.iter().map(|m| m.content.clone()).collect::<Vec<_>>().join("\n");
    for secret in ["provider-secret", "HTTP 500", "upstream", "provider_secret_error", "mock failure"] {
        assert!(!all_messages.contains(secret), "raw error text never reaches chat: {all_messages}");
    }
    assert!(
        !events.iter().any(|e| matches!(e, ChatEvent::Error { .. })),
        "no raw error bubble for model failures"
    );
    for event in &events {
        if let ChatEvent::Error { message, .. } = event {
            panic!("unexpected raw error event: {message}");
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn empty_model_reply_is_retried_once_then_plain_reason_and_next_turn_works() {
    let dir = new_company("empty-reply");
    let hand = hire_hand(&dir, "Mara Chen", "ops", "").unwrap().hands[0].clone();
    let (url, log) = spawn_model(Arc::new(|_, call| {
        if call <= 2 {
            MockReply::ok("")
        } else {
            MockReply::ok("Here is the real answer.")
        }
    }))
    .await;
    point_at(&dir, url);
    let channel = format!("hand-{}", hand.id);
    let events = send_with(&dir, &channel, "What is my invoice total?", None).await;
    assert_eq!(log.lock().unwrap().bodies.len(), 2, "one silent retry, then give up");
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 1, "one plain line for the empty reply");
    assert_eq!(replies[0].content, MODEL_EMPTY_LINE);
    assert!(MODEL_EMPTY_LINE.contains("empty reply"));
    assert!(!replies.iter().any(|m| m.content.trim().is_empty()), "no silent empty message");
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })));

    let _ = send_with(&dir, &channel, "Try the invoice total again.", None).await;
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 2);
    assert_eq!(replies[1].content, "Here is the real answer.");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn room_hand_whose_answer_is_filtered_ends_with_a_short_plain_line() {
    let dir = new_company("room-quiet");
    hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let state = load_state(&dir).unwrap();
    let ids: Vec<i64> = state.hands.iter().map(|h| h.id).collect();
    let router: Arc<dyn Fn(&str, usize) -> MockReply + Send + Sync> = Arc::new(|body: &str, _n: usize| {
        if body.contains("You are Mara Chen") {
            MockReply::ok("The board is moving; I'll check the open jobs.")
        } else {
            MockReply::ok("I agree.")
        }
    });
    let (url, _log) = spawn_model(router).await;
    point_at(&dir, url);
    send_with(&dir, "general", "Quick check in, both of you.", Some(ids.clone())).await;
    let replies = hand_messages(&dir);
    assert_eq!(replies.len(), 2, "no addressed hand stays silent");
    for id in &ids {
        assert!(replies.iter().any(|m| m.hand_id == Some(*id)));
    }
    assert!(replies.iter().any(|m| m.content == QUIET_REPLY_LINE));
    assert!(!replies.iter().any(|m| m.content.trim() == "I agree."));
}
