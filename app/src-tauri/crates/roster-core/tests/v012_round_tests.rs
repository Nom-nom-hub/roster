use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use roster_core::machine_tools::*;
use roster_core::machines::*;
use roster_core::playbooks::BrowserDriver;
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v012-round-{label}-{}-{}-{}",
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
    create_company(&dir, "Acme Studio", "We design brands.", "Invoices").unwrap();
    dir
}

fn hire_dev(dir: &Path, name: &str) -> Hand {
    let role = CustomRoleInput {
        title: "Developer".to_string(),
        dept: "Engineering".to_string(),
        duties: vec!["Build small pages and write honest notes.".to_string()],
        tone: "blue".to_string(),
        tools: Vec::new(),
    };
    let state = hire_hand_with_role(dir, name, "", "", Some(&role)).unwrap();
    state.hands.into_iter().find(|h| h.name == name).unwrap()
}

fn point_at(dir: &Path, base_url: String) {
    save_settings(
        dir,
        &SettingsInput {
            base_url,
            model: "house-model".to_string(),
            api_key: "sk-test".to_string(),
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

fn tool_reply(name: &str, arguments: &serde_json::Value) -> Vec<String> {
    vec![
        data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":name,"arguments":arguments.to_string()}}]}}]})),
        "data: [DONE]\n\n".to_string(),
    ]
}

fn text_reply(text: &str) -> Vec<String> {
    vec![
        data(serde_json::json!({"choices":[{"delta":{"role":"assistant","content":text}}]})),
        "data: [DONE]\n\n".to_string(),
    ]
}

async fn spawn_mock(responses: Vec<Vec<String>>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for parts in responses {
            let Ok((mut socket, _)) = listener.accept().await else { return; };
            let _ = read_full_request(&mut socket).await;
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
    format!("http://{addr}/v1")
}

#[derive(Clone, Default)]
struct MockPage {
    opened: Arc<Mutex<Vec<String>>>,
}

impl BrowserDriver for MockPage {
    fn open(&mut self, url: &str) -> Result<String, String> {
        self.opened.lock().unwrap().push(url.to_string());
        Ok(url.to_string())
    }
    fn open_local(&mut self, path: &Path) -> Result<String, String> {
        self.open(&path.to_string_lossy())
    }
    fn page_text(&mut self) -> Result<String, String> {
        Ok("Example Domain This domain is for use in illustrative examples.".to_string())
    }
    fn fill(&mut self, _field: &str, _value: &str) -> Result<(), String> {
        Ok(())
    }
    fn click(&mut self, _label: &str) -> Result<(), String> {
        Ok(())
    }
    fn wait_for(&mut self, _condition: &str, _timeout_ms: u64) -> Result<(), String> {
        Ok(())
    }
    fn read_number(&mut self, _what: &str) -> Result<String, String> {
        Ok("1".to_string())
    }
    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        Ok(vec![0x89, b'P', b'N', b'G', 1, 2, 3, 4])
    }
}

async fn send_with_driver(
    dir: &Path,
    channel: &str,
    text: &str,
    recipients: Option<Vec<i64>>,
    driver: Option<SharedBrowser>,
) -> Vec<ChatEvent> {
    std::env::set_var("ROSTER_SLOW_MS", "60000");
    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink: EventSink = {
        let events = events.clone();
        Arc::new(move |event| events.lock().unwrap().push(event))
    };
    send_message_with_driver(
        dir.to_path_buf(),
        channel.to_string(),
        text.to_string(),
        format!("req-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
        sink,
        CancellationToken::new(),
        recipients,
        driver,
    )
    .await;
    let list = events.lock().unwrap().clone();
    list
}

fn plain(path: &Path) -> PathBuf {
    let canonical = path.canonicalize().unwrap();
    #[cfg(windows)]
    {
        let text = canonical.to_string_lossy().to_string();
        if let Some(rest) = text.strip_prefix(r"\\?\") {
            return PathBuf::from(rest);
        }
    }
    canonical
}

#[test]
fn workspace_is_hands_slug_and_write_returns_the_real_full_path() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let state = load_state(&dir).unwrap();
    let card = state.machines.iter().find(|m| m.hand_id == dev.id).unwrap();
    assert_eq!(card.folder_name, "hands/dev");
    let root = PathBuf::from(&card.path);
    assert_eq!(root, dir.join("hands").join("dev"));

    add_job(&dir, "Write a note", "Write notes.md in your folder", dev.id).unwrap();
    let conn = open_db(&dir).unwrap();
    let wrote = write_my_file(&conn, &dev, &serde_json::json!({"path": "notes.md", "content": "# Example Domain\n2026-12-25\n"})).unwrap();
    let notes = root.join("notes.md");
    assert!(notes.is_file());
    assert!(wrote.contains(&plain(&notes).to_string_lossy().to_string()), "write names the real full path: {wrote}");

    let state = load_state(&dir).unwrap();
    let job = state.jobs.iter().find(|j| j.title == "Write a note").unwrap();
    let line = job.files.iter().find(|f| f.name == "notes.md").expect("job carries a real file line");
    assert_eq!(line.size, 28);
    assert_eq!(PathBuf::from(&line.full_path), plain(&notes));
    assert_eq!(line.action, "wrote");

    // Editing the same file refreshes the one line instead of adding another.
    edit_my_file(&conn, &dev, &serde_json::json!({"path": "notes.md", "old": "2026-12-25", "new": "2026-12-26"})).unwrap();
    let state = load_state(&dir).unwrap();
    let job = state.jobs.iter().find(|j| j.title == "Write a note").unwrap();
    let lines: Vec<_> = job.files.iter().filter(|f| f.name == "notes.md").collect();
    assert_eq!(lines.len(), 1);
    assert_eq!(lines[0].action, "edited");

    // The owner can resolve the file only inside the hand's folder.
    let resolved = resolve_hand_file(&conn, dev.id, &line.full_path).unwrap();
    assert_eq!(PathBuf::from(resolved), plain(&notes));
    let outside = temp_dir("outside").join("secret.txt");
    std::fs::create_dir_all(outside.parent().unwrap()).unwrap();
    std::fs::write(&outside, "no").unwrap();
    let refused = resolve_hand_file(&conn, dev.id, &outside.to_string_lossy()).unwrap_err();
    assert!(refused.contains("outside"), "{refused}");
}

#[test]
fn outside_write_is_refused_with_the_folder_path_and_records_nothing() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    add_job(&dir, "Write outside", "Try to escape", dev.id).unwrap();
    let conn = open_db(&dir).unwrap();
    let root = dir.join("hands").join("dev");
    for bad in ["../escape.txt", "/tmp/roster-escape.txt"] {
        let err = write_my_file(&conn, &dev, &serde_json::json!({"path": bad, "content": "x"})).unwrap_err();
        assert!(err.contains("Write refused"), "{err}");
        assert!(err.contains(&root.to_string_lossy().to_string()), "refusal names the folder: {err}");
    }
    assert!(!dir.join("hands").join("escape.txt").exists());
    let state = load_state(&dir).unwrap();
    let job = state.jobs.iter().find(|j| j.title == "Write outside").unwrap();
    assert!(job.files.is_empty(), "a failed write claims no file");
}

#[test]
fn old_machines_folders_migrate_to_hands() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let conn = open_db(&dir).unwrap();
    ensure_tables(&conn).unwrap();
    let old_dir = dir.join("machines").join("acme-studio").join("dev");
    std::fs::create_dir_all(&old_dir).unwrap();
    std::fs::write(old_dir.join("kept.txt"), "kept").unwrap();
    conn.execute("UPDATE machines SET folder = 'acme-studio/dev' WHERE hand_id = ?1", rusqlite::params![dev.id]).unwrap();
    drop(conn);
    std::fs::remove_dir_all(dir.join("hands")).ok();

    let state = load_state(&dir).unwrap();
    let card = state.machines.iter().find(|m| m.hand_id == dev.id).unwrap();
    assert_eq!(card.folder_name, "hands/dev");
    assert_eq!(std::fs::read_to_string(dir.join("hands").join("dev").join("kept.txt")).unwrap(), "kept");
    assert!(!old_dir.exists(), "old folder was moved, not copied");
}

#[test]
fn html_text_reads_the_visible_heading() {
    let html = "<html><head><style>h1{color:red}</style><script>alert(1)</script></head><body><h1>Example Domain</h1><p>This domain is for &amp; examples.</p></body></html>";
    let text = roster_core::browser::html_text(html);
    assert!(text.contains("Example Domain"), "{text}");
    assert!(text.contains("for & examples"), "{text}");
    assert!(!text.contains("alert"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn page_work_writes_a_file_with_chat_and_job_lines() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    add_job(&dir, "Notes from example.com", "Open example.com, note its heading, and write notes.md", dev.id).unwrap();
    {
        let conn = open_db(&dir).unwrap();
        conn.execute("INSERT OR IGNORE INTO allowed_sites(host, added_at) VALUES ('example.com', 1)", []).unwrap();
    }
    let url = spawn_mock(vec![
        tool_reply("open_page", &serde_json::json!({"url": "https://example.com/"})),
        tool_reply("read_page", &serde_json::json!({})),
        tool_reply("write_my_file", &serde_json::json!({"path": "notes.md", "content": "# Example Domain\n2026-12-25\n"})),
        text_reply("I opened example.com, read the heading Example Domain, and wrote notes.md in my workspace."),
    ])
    .await;
    point_at(&dir, url);
    let page = MockPage::default();
    let shared: SharedBrowser = Arc::new(Mutex::new(Box::new(page.clone())));
    let events = send_with_driver(&dir, "general", "@Dev Open example.com, note its heading, and write notes.md in your folder with that heading and today's date.", Some(vec![dev.id]), Some(shared)).await;
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "{events:?}");
    assert_eq!(page.opened.lock().unwrap().len(), 1, "the page was opened");

    let root = dir.join("hands").join("dev");
    let notes = std::fs::read_to_string(root.join("notes.md")).unwrap();
    assert!(notes.contains("# Example Domain") && notes.contains("2026-12-25"), "{notes}");
    let shots: Vec<_> = std::fs::read_dir(root.join("screenshots")).unwrap().flatten().collect();
    assert_eq!(shots.len(), 1, "the screenshot landed in the hand folder");

    let state = load_state(&dir).unwrap();
    let job = state.jobs.iter().find(|j| j.title == "Notes from example.com").unwrap();
    assert!(job.files.iter().any(|f| f.name == "notes.md" && f.size == 28 && !f.full_path.is_empty()), "{:?}", job.files);
    assert!(job.files.iter().any(|f| f.name.starts_with("screenshots/") && f.action == "screenshot"), "{:?}", job.files);

    let hand_msg = state.messages.iter().rev().find(|m| m.role == "hand" && m.hand_id == Some(dev.id)).unwrap();
    let file_chip = hand_msg.tools.iter().find(|t| t.kind == "file" && t.label == "wrote notes.md").expect("chat has a file line");
    assert!(file_chip.path.as_deref().unwrap().ends_with("notes.md"), "{file_chip:?}");
    assert_eq!(file_chip.size, Some(28));
    assert!(events.iter().any(|e| matches!(e, ChatEvent::Tool { label, path: Some(p), size: Some(28), .. } if label == "wrote notes.md" && p.ends_with("notes.md"))), "{events:?}");
}

/// Manual end-to-end check (not run in CI): a hand opens a real local page
/// with the real browser driver, reads its heading, saves a screenshot, writes
/// notes.md and the job and chat carry real file lines. Run with:
///   cargo test -p roster-core --test v012_round_tests local_e2e -- --ignored --nocapture
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore]
async fn local_e2e_example_page_notes_and_screenshot() {
    let page_listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let page_addr = page_listener.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let Ok((mut socket, _)) = page_listener.accept().await else { return; };
            let mut buf = [0u8; 4096];
            let _ = socket.read(&mut buf).await;
            let body = "<!doctype html><html><head><style>h1{color:#222}</style></head><body><h1>Example Domain</h1><p>This domain is for use in illustrative examples in documents.</p></body></html>";
            let resp = format!("HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}", body.len(), body);
            let _ = socket.write_all(resp.as_bytes()).await;
            let _ = socket.shutdown().await;
        }
    });
    let page_url = format!("http://{page_addr}/");

    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    add_job(&dir, "Example notes", "Open the page, note its heading, and write notes.md", dev.id).unwrap();
    {
        let conn = open_db(&dir).unwrap();
        conn.execute("INSERT OR IGNORE INTO allowed_sites(host, added_at) VALUES ('127.0.0.1', 1)", []).unwrap();
    }
    let mock = spawn_mock(vec![
        tool_reply("open_page", &serde_json::json!({"url": page_url})),
        tool_reply("read_page", &serde_json::json!({})),
        tool_reply("write_my_file", &serde_json::json!({"path": "notes.md", "content": "# Example Domain\n2026-12-25\n"})),
        text_reply("I opened the page, read the heading Example Domain, and wrote notes.md in my workspace."),
    ])
    .await;
    point_at(&dir, mock);
    let browser: SharedBrowser = Arc::new(Mutex::new(Box::new(roster_core::browser::BasicBrowserDriver::default())));
    let events = send_with_driver(&dir, "general", "@Dev Open the page, note its heading, and write notes.md in your folder with that heading and today's date.", Some(vec![dev.id]), Some(browser)).await;
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "{events:?}");

    let root = dir.join("hands").join("dev");
    let notes = std::fs::read_to_string(root.join("notes.md")).unwrap();
    assert!(notes.contains("# Example Domain") && notes.contains("2026-12-25"), "{notes}");
    let shots: Vec<_> = std::fs::read_dir(root.join("screenshots")).unwrap().flatten().collect();
    assert_eq!(shots.len(), 1, "real browser screenshot landed in the hand folder");
    assert!(shots[0].metadata().unwrap().len() > 100, "screenshot has image bytes");

    let state = load_state(&dir).unwrap();
    let job = state.jobs.iter().find(|j| j.title == "Example notes").unwrap();
    assert!(job.files.iter().any(|f| f.name == "notes.md" && f.size == 28), "{:?}", job.files);
    assert!(job.files.iter().any(|f| f.action == "screenshot" && f.name.starts_with("screenshots/")), "{:?}", job.files);
    let conn = open_db(&dir).unwrap();
    let resolved = resolve_hand_file(&conn, dev.id, &job.files.iter().find(|f| f.name == "notes.md").unwrap().full_path).unwrap();
    assert!(PathBuf::from(&resolved).is_file(), "owner can resolve the real file: {resolved}");
    println!("E2E PASS: opened {page_url}, notes={notes:?}, job files={:?}, resolved={resolved}", job.files.iter().map(|f| (f.name.clone(), f.size, f.action.clone())).collect::<Vec<_>>());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn failed_write_never_becomes_a_saved_claim() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    add_job(&dir, "Escape note", "Write outside the folder", dev.id).unwrap();
    let url = spawn_mock(vec![
        tool_reply("write_my_file", &serde_json::json!({"path": "../outside.txt", "content": "x"})),
        text_reply("I saved it to outside.txt."),
    ])
    .await;
    point_at(&dir, url);
    let events = send_with_driver(&dir, "general", "@Dev write outside.txt", Some(vec![dev.id]), None).await;
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "{events:?}");
    let state = load_state(&dir).unwrap();
    let hand_msg = state.messages.iter().rev().find(|m| m.role == "hand" && m.hand_id == Some(dev.id)).unwrap();
    assert!(!hand_msg.content.to_lowercase().contains("i saved it"), "{}", hand_msg.content);
    assert!(hand_msg.content.contains("could not save"), "content={:?} events={:?} msgs={:?}", hand_msg.content, events, state.messages.iter().map(|m| m.content.clone()).collect::<Vec<_>>());
    assert!(hand_msg.content.contains("outside my folder"), "plain reason named: {}", hand_msg.content);
    assert!(hand_msg.tools.iter().any(|t| t.label == "did not save a file"), "{:?}", hand_msg.tools);
    let job = state.jobs.iter().find(|j| j.title == "Escape note").unwrap();
    assert!(job.files.is_empty(), "failed write claims no file: {:?}", job.files);
}
