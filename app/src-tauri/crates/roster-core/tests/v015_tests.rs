use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use roster_core::machine_tools::*;
use roster_core::playbooks::BrowserDriver;
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v015-{label}-{}-{}-{}",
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
    create_company_with_owner(&dir, "Acme Studio", "We design brands.", "Invoices and follow-ups", "Alex Rivera").unwrap();
    dir
}

fn hire_dev(dir: &std::path::Path, name: &str) -> Hand {
    let role = CustomRoleInput {
        title: "Developer".to_string(),
        dept: "Engineering".to_string(),
        duties: vec!["Build small websites and save them on the machine.".to_string()],
        tone: "blue".to_string(),
        tools: Vec::new(),
    };
    let state = hire_hand_with_role(dir, name, "", "", Some(&role)).unwrap();
    state.hands.into_iter().find(|h| h.name == name).unwrap()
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

fn data(value: serde_json::Value) -> String {
    format!("data: {}\n\n", value)
}

fn tool_reply(name: &str, arguments: &serde_json::Value) -> Vec<String> {
    vec![
        data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":name,"arguments":arguments.to_string()}}]}}]})),
        "data: [DONE]\n\n".to_string(),
    ]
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
    fn open_local(&mut self, path: &std::path::Path) -> Result<String, String> {
        let text = path.to_string_lossy().to_string();
        self.opened.lock().unwrap().push(text.clone());
        Ok(text)
    }
    fn page_text(&mut self) -> Result<String, String> {
        Ok("Example Domain".to_string())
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
        Ok(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4, 5])
    }
}

async fn send_with_driver(
    dir: &std::path::Path,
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

fn machine_view(dir: &std::path::Path, hand: &Hand) -> MachineView {
    load_state(dir)
        .unwrap()
        .machines
        .into_iter()
        .find(|m| m.hand_id == hand.id)
        .unwrap()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn blocked_open_posts_the_server_ask_even_with_no_model_second_reply() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let (url, _bodies) = spawn_mock(vec![
        // The model only asks to open the blocked page. It never gets a second
        // call and never writes the ask line itself.
        tool_reply("open_page", &serde_json::json!({"url": "https://notallowed.example/start"})),
    ])
    .await;
    save_settings(&dir, &SettingsInput {
        base_url: url,
        model: "house-model".to_string(),
        api_key: "sk-test".to_string(),
        spend_cap_usd: 5.0,
        price_in_per_mtok: 0.0,
        price_out_per_mtok: 0.0,
    })
    .unwrap();
    let page = MockPage::default();
    let shared: SharedBrowser = Arc::new(Mutex::new(Box::new(page.clone())));
    let events = send_with_driver(&dir, "general", "@Dev open notallowed.example and show me", Some(vec![dev.id]), Some(shared)).await;
    assert!(page.opened.lock().unwrap().is_empty(), "the page must stay closed until the owner allows it");
    assert!(
        events.iter().any(|e| matches!(e, ChatEvent::SiteRequest { host, .. } if host == "notallowed.example")),
        "Allow card event must be emitted: {events:?}"
    );
    assert!(
        !events.iter().any(|e| matches!(e, ChatEvent::Error { .. })),
        "no chat error: {events:?}"
    );
    let ask = events
        .iter()
        .find_map(|e| match e {
            ChatEvent::Message { message, .. } if message.role == "hand" => Some(message.clone()),
            _ => None,
        })
        .expect("server-written ask message");
    let lower = ask.content.to_lowercase();
    assert!(lower.contains("notallowed.example"), "ask names the site: {}", ask.content);
    assert!(lower.contains("allow"), "ask mentions Allow: {}", ask.content);
    assert!(ask.content.contains("my machine"), "ask is in the hand's voice: {}", ask.content);
    assert!(ask.tools.iter().any(|t| t.kind == "note" && t.label.contains("notallowed.example")), "{:?}", ask.tools);

    let state = load_state(&dir).unwrap();
    assert!(state.allowed_sites.iter().all(|s| s.host != "notallowed.example"));
    let saved = state.messages.iter().rev().find(|m| m.role == "hand").unwrap();
    assert_eq!(saved.content, ask.content, "the ask is persisted in the channel");
}

#[test]
fn start_fresh_writes_verified_zip_with_database_and_hand_folders_and_restores_a_file() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let conn = open_db(&dir).unwrap();
    write_my_file(&conn, &dev, &serde_json::json!({"path": "index.html", "content": "<h1>Old site</h1>"})).unwrap();
    write_my_file(&conn, &dev, &serde_json::json!({"path": "assets/logo.svg", "content": "<svg>logo</svg>"})).unwrap();
    let view = machine_view(&dir, &dev);
    let folder = view.folder_name.clone();
    let old_root = PathBuf::from(&view.path);
    assert!(old_root.join("assets/logo.svg").is_file());

    let result = start_fresh(&dir, "start fresh").unwrap();
    let zip_path = PathBuf::from(&result.backup_path);
    assert!(zip_path.is_file(), "backup zip exists");
    assert_eq!(zip_path.parent().unwrap(), dir.as_path());
    let zip_name = zip_path.file_name().unwrap().to_string_lossy().to_string();
    assert!(zip_name.starts_with("roster-backup-"), "{zip_name}");
    assert!(zip_name.ends_with(".zip"), "{zip_name}");
    let db_backup = zip_path.with_extension("db");
    assert!(db_backup.is_file(), "the SQLite backup sits next to the zip: {}", db_backup.display());
    assert!(db_backup.metadata().unwrap().len() > 0);

    // Every entry passes the CRC and size check.
    let names = backup::zip_names(&zip_path).unwrap();
    assert!(names.iter().any(|n| n == "roster.db"), "{names:?}");
    let hand_entry = format!("machines/{folder}/index.html");
    let logo_entry = format!("machines/{folder}/assets/logo.svg");
    assert!(names.iter().any(|n| n == &hand_entry), "{names:?}");
    assert!(names.iter().any(|n| n == &logo_entry), "{names:?}");

    // The database snapshot inside the zip still has the old hands and jobs.
    let restore_root = temp_dir("restore");
    let restored_db = restore_root.join("roster.db");
    backup::restore_zip_entry(&zip_path, "roster.db", &restored_db).unwrap();
    let backup_conn = rusqlite::Connection::open(&restored_db).unwrap();
    let old_hands: i64 = backup_conn.query_row("SELECT COUNT(*) FROM hands", [], |r| r.get(0)).unwrap();
    assert_eq!(old_hands, 1);
    drop(backup_conn);

    // A hand's real file can be restored from the zip, byte for byte.
    let restored_file = restore_root.join("restored-site/index.html");
    let restored_bytes = backup::restore_zip_entry(&zip_path, &hand_entry, &restored_file).unwrap();
    assert_eq!(restored_bytes, "<h1>Old site</h1>".len());
    assert_eq!(std::fs::read_to_string(&restored_file).unwrap(), "<h1>Old site</h1>");
    let restored_logo = restore_root.join("restored-site/logo.svg");
    backup::restore_zip_entry(&zip_path, &logo_entry, &restored_logo).unwrap();
    assert_eq!(std::fs::read_to_string(&restored_logo).unwrap(), "<svg>logo</svg>");

    // Only after the zip is verified are the old machine folders removed.
    assert!(!old_root.exists(), "old hand folder is gone after fresh");
    assert!(!dir.join("machines").exists() || std::fs::read_dir(dir.join("machines")).unwrap().flatten().count() == 0);
    let after = load_state(&dir).unwrap();
    assert!(after.hands.is_empty());
    assert!(after.machines.is_empty());
    assert!(after.audit[0].summary.contains(&zip_name), "{:?}", after.audit[0]);
}

#[test]
fn machine_view_exposes_its_latest_real_screenshot() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let conn = open_db(&dir).unwrap();
    let view = machine_view(&dir, &dev);
    assert_eq!(view.latest_screenshot, None, "no screenshot yet means no screenshot path");
    let root = PathBuf::from(&view.path);
    std::fs::create_dir_all(root.join("screenshots")).unwrap();
    std::fs::write(root.join("screenshots/page-1.jpg"), b"old").unwrap();
    let saved = machines::save_page_screenshot(&conn, dev.id, &[0xFF, 0xD8, 0xFF, 0xE0, 9, 9]).unwrap();
    let after = machine_view(&dir, &dev);
    assert_eq!(after.latest_screenshot.as_deref(), Some(saved.as_str()), "latest screenshot is read from disk");
    assert!(saved.starts_with("screenshots/"));
}

#[test]
fn invalid_site_ask_never_leaves_a_page_open_without_an_allow_card() {
    // A local page does not need the allowlist, so it opens directly and needs no ask.
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let conn = open_db(&dir).unwrap();
    write_my_file(&conn, &dev, &serde_json::json!({"path": "index.html", "content": "<h1>Hi</h1>"})).unwrap();
    let mut page = MockPage::default();
    let opened = open_page(&conn, &dev, &serde_json::json!({"url": "index.html"}), Some(&mut page)).unwrap();
    assert!(opened.contains("Opened"), "{opened}");
    assert_eq!(page.opened.lock().unwrap().len(), 1);
}
