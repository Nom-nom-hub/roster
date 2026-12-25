use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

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
        "roster-v014-{label}-{}-{}-{}",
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
    create_company(&dir, "Acme Studio", "We design brands for small shops.", "Invoices and follow-ups").unwrap();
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

fn point_at(dir: &std::path::Path, base_url: String, api_key: &str) -> SettingsInput {
    let input = SettingsInput {
        base_url,
        model: "house-model".to_string(),
        api_key: api_key.to_string(),
        spend_cap_usd: 7.5,
        price_in_per_mtok: 1.25,
        price_out_per_mtok: 2.5,
    };
    save_settings(dir, &input).unwrap();
    input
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

#[derive(Default)]
struct PageState {
    opened: Vec<String>,
    local: Vec<String>,
    page_text: String,
}

#[derive(Clone, Default)]
struct MockPage {
    state: Arc<Mutex<PageState>>,
}

impl MockPage {
    fn with_text(text: &str) -> Self {
        let page = Self::default();
        page.state.lock().unwrap().page_text = text.to_string();
        page
    }
    fn opened(&self) -> Vec<String> {
        self.state.lock().unwrap().opened.clone()
    }
    fn local(&self) -> Vec<String> {
        self.state.lock().unwrap().local.clone()
    }
}

impl BrowserDriver for MockPage {
    fn open(&mut self, url: &str) -> Result<String, String> {
        self.state.lock().unwrap().opened.push(url.to_string());
        Ok(url.to_string())
    }
    fn open_local(&mut self, path: &std::path::Path) -> Result<String, String> {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut state = self.state.lock().unwrap();
        state.local.push(path.to_string_lossy().to_string());
        if state.page_text.is_empty() {
            state.page_text = text;
        }
        Ok(path.to_string_lossy().to_string())
    }
    fn page_text(&mut self) -> Result<String, String> {
        Ok(self.state.lock().unwrap().page_text.clone())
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

fn dev_root(dir: &std::path::Path, hand: &Hand) -> PathBuf {
    let state = load_state(dir).unwrap();
    let view = state.machines.iter().find(|m| m.hand_id == hand.id).unwrap();
    PathBuf::from(&view.path)
}

/* ------------------------------------------------ file tools and escapes */

#[test]
fn file_tools_stay_inside_own_folder_and_enforce_limits() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let conn = open_db(&dir).unwrap();
    let machine = machine_tools::my_machine(&conn, &dev).unwrap();
    let root = dev_root(&dir, &dev);
    assert!(machine.contains("Folder:"), "{machine}");
    assert!(machine.contains(root.to_string_lossy().as_ref()), "{machine}");
    assert!(machine.contains("Power: on"), "{machine}");
    assert!(machine.contains("Files: 0"), "{machine}");

    write_my_file(&conn, &dev, &serde_json::json!({"path": "index.html", "content": "<h1>Hello</h1>"})).unwrap();
    write_my_file(&conn, &dev, &serde_json::json!({"path": "styles.css", "content": "body { color: #fff; }"})).unwrap();
    edit_my_file(&conn, &dev, &serde_json::json!({"path": "index.html", "old": "Hello", "new": "Hello, team"})).unwrap();
    let read = read_my_file(&conn, &dev, &serde_json::json!({"path": "index.html"})).unwrap();
    assert!(read.contains("Hello, team"), "{read}");
    let list = list_my_files(&conn, &dev, &serde_json::json!({})).unwrap();
    assert!(list.contains("index.html") && list.contains("styles.css"), "{list}");
    assert!(root.join("index.html").is_file());
    assert!(root.join("styles.css").is_file());
    let machine = machine_tools::my_machine(&conn, &dev).unwrap();
    assert!(machine.contains("Files: 2"), "{machine}");

    // Path escapes are refused with a clear reason.
    let outside = root.parent().unwrap().parent().unwrap().join("outside-secret.txt");
    std::fs::write(&outside, "top secret").unwrap();
    for bad in ["../outside-secret.txt", "sub/../../outside-secret.txt", outside.to_string_lossy().as_ref()] {
        let error = read_my_file(&conn, &dev, &serde_json::json!({"path": bad})).unwrap_err();
        assert!(error.contains("refused") || error.contains("not found") || error.contains("No file"), "{bad}: {error}");
        assert!(!error.contains("top secret"), "outside data must not leak: {error}");
    }
    let error = write_my_file(&conn, &dev, &serde_json::json!({"path": "../escape.txt", "content": "x"})).unwrap_err();
    assert!(error.contains("Path refused"), "{error}");
    assert!(!root.parent().unwrap().join("escape.txt").exists());

    // Oversized write is refused before touching disk.
    let big = "x".repeat(MAX_WRITE_BYTES + 1);
    let error = write_my_file(&conn, &dev, &serde_json::json!({"path": "big.txt", "content": big})).unwrap_err();
    assert!(error.contains("Write refused") && error.contains("per-write limit"), "{error}");
    assert!(!root.join("big.txt").exists());

    // A symlink that leaves the folder is refused.
    #[cfg(unix)]
    {
        let link = root.join("link.txt");
        std::os::unix::fs::symlink(&outside, &link).unwrap();
        let error = read_my_file(&conn, &dev, &serde_json::json!({"path": "link.txt"})).unwrap_err();
        assert!(error.contains("Path refused") && error.contains("leaves your own machine folder"), "{error}");
        let error = write_my_file(&conn, &dev, &serde_json::json!({"path": "link.txt", "content": "overwrite"})).unwrap_err();
        assert!(error.contains("Path refused"), "{error}");
        assert_eq!(std::fs::read_to_string(&outside).unwrap(), "top secret");
    }
}

#[test]
fn run_command_refuses_elevation_destruction_and_timeouts_cleanly() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let conn = open_db(&dir).unwrap();

    let refused = run_command(&conn, &dev, &serde_json::json!({"command": "rm -rf /"})).unwrap_err();
    assert!(refused.contains("Command refused") && refused.contains("destructive"), "{refused}");
    let refused = run_command(&conn, &dev, &serde_json::json!({"command": "sudo ls"})).unwrap_err();
    assert!(refused.contains("elevation"), "{refused}");
    let escaped = run_command(&conn, &dev, &serde_json::json!({"command": "cat ../secret.txt"})).unwrap_err();
    assert!(escaped.contains("Command refused") && escaped.contains("parent folder"), "{escaped}");
    let escaped = run_command(&conn, &dev, &serde_json::json!({"command": "cat /etc/passwd"})).unwrap_err();
    assert!(escaped.contains("Command refused") && escaped.contains("absolute path"), "{escaped}");

    // A quick command runs in the hand folder and shows its output.
    #[cfg(windows)]
    let ok_cmd = "dir";
    #[cfg(not(windows))]
    let ok_cmd = "pwd";
    let ok = run_command(&conn, &dev, &serde_json::json!({"command": ok_cmd})).unwrap();
    assert!(ok.contains("exit code 0"), "{ok}");

    // A slow command is stopped cleanly at the limit.
    #[cfg(windows)]
    let slow_cmd = "ping -n 6 127.0.0.1";
    #[cfg(not(windows))]
    let slow_cmd = "sleep 5";
    std::env::set_var("ROSTER_COMMAND_TIMEOUT_MS", "250");
    let started = std::time::Instant::now();
    let timeout = run_command(&conn, &dev, &serde_json::json!({"command": slow_cmd})).unwrap_err();
    std::env::remove_var("ROSTER_COMMAND_TIMEOUT_MS");
    assert!(timeout.contains("timed out") && timeout.contains("was stopped"), "{timeout}");
    assert!(started.elapsed() < Duration::from_secs(4), "timeout should stop quickly");
}

/* --------------------------------------- page allowlist and read screenshot */

#[test]
fn non_allowlisted_page_asks_owner_and_does_not_open_then_allow_opens() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let conn = open_db(&dir).unwrap();
    let mut page = MockPage::with_text("Example Domain");

    let blocked = open_page(&conn, &dev, &serde_json::json!({"url": "https://example.com/pricing"}), Some(&mut page)).unwrap_err();
    assert!(blocked.starts_with("SITE_BLOCKED:example.com::https://example.com/pricing"), "{blocked}");
    assert!(page.opened().is_empty(), "the driver must not be called before the owner allows the site");

    playbooks::allow_site(&dir, "example.com").unwrap();
    let opened = open_page(&conn, &dev, &serde_json::json!({"url": "https://example.com/pricing"}), Some(&mut page)).unwrap();
    assert!(opened.contains("Opened https://example.com/pricing"), "{opened}");
    assert_eq!(page.opened(), vec!["https://example.com/pricing".to_string()]);
    let read = read_page(&conn, &dev, Some(&mut page)).unwrap();
    assert!(read.contains("Example Domain"), "{read}");
    let root = dev_root(&dir, &dev);
    let shots: Vec<_> = std::fs::read_dir(root.join("screenshots")).unwrap().flatten().collect();
    assert_eq!(shots.len(), 1, "read_page saves one screenshot in the hand folder");
    assert!(shots[0].path().to_string_lossy().ends_with(".jpg"));
}

/* ------------------------------ real chat flow: Dev builds a small website */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chat_flow_dev_builds_website_and_files_exist_on_disk() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let root = dev_root(&dir, &dev);
    let html = "<!doctype html><html><head><link rel=\"stylesheet\" href=\"styles.css\"><title>Pine Cafe</title></head><body><h1>Pine Cafe</h1><p>Fresh coffee on Oak Street.</p><img src=\"picture.svg\" alt=\"A cup of coffee\"></body></html>";
    let css = "body { margin: 0; background: #12161c; color: #f4f1ea; font-family: sans-serif; }";
    let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"320\" height=\"180\"><rect width=\"320\" height=\"180\" fill=\"#c98b4a\"/></svg>";
    let (url, bodies) = spawn_mock(vec![
        tool_reply("write_my_file", &serde_json::json!({"path": "index.html", "content": html})),
        tool_reply("write_my_file", &serde_json::json!({"path": "styles.css", "content": css})),
        tool_reply("write_my_file", &serde_json::json!({"path": "picture.svg", "content": svg})),
        tool_reply("open_page", &serde_json::json!({"url": "index.html"})),
        tool_reply("read_page", &serde_json::json!({})),
        text_reply(&format!(
            "Done. I built the one-page site on my machine in {} with index.html, styles.css and picture.svg, opened it, read it and saved a screenshot.",
            root.display()
        )),
    ])
    .await;
    point_at(&dir, url, "sk-test");

    let page = MockPage::default();
    let shared: SharedBrowser = Arc::new(Mutex::new(Box::new(page.clone())));
    let events = send_with_driver(&dir, "general", "@Dev build me a small website with one page and a picture, save it on your machine and show me", Some(vec![dev.id]), Some(shared)).await;
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "no chat errors: {events:?}");

    // Real files exist on disk in Dev's machine folder.
    let html_disk = std::fs::read_to_string(root.join("index.html")).expect("index.html exists on disk");
    assert!(html_disk.contains("Pine Cafe"));
    let css_disk = std::fs::read_to_string(root.join("styles.css")).expect("styles.css exists on disk");
    assert!(css_disk.contains("background"));
    assert!(root.join("picture.svg").is_file());
    let shots: Vec<_> = std::fs::read_dir(root.join("screenshots")).unwrap().flatten().collect();
    assert_eq!(shots.len(), 1, "read_page saved the screenshot on disk");
    assert!(shots[0].metadata().unwrap().len() > 0);
    assert_eq!(page.local().len(), 1, "open_page opened the local file in the browser driver");
    assert!(page.local()[0].ends_with("index.html"));

    // The hand's message carries compact file/page cards saved with it.
    let state = load_state(&dir).unwrap();
    let hand_msg = state.messages.iter().rev().find(|m| m.role == "hand" && m.hand_id == Some(dev.id)).unwrap();
    let kinds: Vec<&str> = hand_msg.tools.iter().map(|t| t.kind.as_str()).collect();
    assert!(kinds.contains(&"file"), "file cards saved: {:?}", hand_msg.tools);
    assert!(kinds.contains(&"page"), "page cards saved: {:?}", hand_msg.tools);
    assert!(hand_msg.tools.iter().any(|t| t.label.contains("wrote index.html")), "{:?}", hand_msg.tools);
    assert!(hand_msg.tools.iter().any(|t| t.label.contains("wrote styles.css")), "{:?}", hand_msg.tools);
    assert!(hand_msg.tools.iter().any(|t| t.label.contains("opened index.html")), "{:?}", hand_msg.tools);

    // The prompt has the one short machine block, the ability rule, no old
    // "no internet" line, and tool descriptions moved into the schema.
    let first = bodies.lock().unwrap()[0].clone();
    assert!(first.contains("Your machine: you work on your own machine, folder"), "machine block missing in prompt");
    assert!(first.contains("You can open pages, read and write files and run commands there."));
    assert!(first.contains("You are a bot in this app, not a person."));
    assert!(first.contains("Answer about your own abilities from your live tool list"));
    assert!(first.contains("Never say you have no tools, no browser or no internet"));
    assert!(first.contains("the one thing that would fix it"));
    assert!(!first.contains("You have no internet"), "old denial line must be gone");
    assert!(first.contains("write_my_file"), "tool names listed");
    assert!(first.contains("Write a file inside your own workspace folder"), "tool description lives in the JSON schema");
    assert!(!first.contains("add a new job; you own it unless another hand is named"), "long tool lines moved out of prompt");
    let prompt_line = first.split("\"role\":\"system\"").next().unwrap_or(&first);
    assert!(prompt_line.len() < 7000 || first.contains("Write a file inside your own machine folder"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chat_site_request_emits_allow_ui_and_does_not_open_until_allowed() {
    let dir = new_company();
    let dev = hire_dev(&dir, "Dev");
    let (url, _bodies) = spawn_mock(vec![
        tool_reply("open_page", &serde_json::json!({"url": "https://notallowed.example/start"})),
    ])
    .await;
    point_at(&dir, url, "sk-test");
    let page = MockPage::with_text("Welcome to Not Allowed");
    let shared: SharedBrowser = Arc::new(Mutex::new(Box::new(page.clone())));
    let events = send_with_driver(&dir, "general", "@Dev open notallowed.example and show me what is there", Some(vec![dev.id]), Some(shared)).await;
    assert!(page.opened().is_empty(), "page must stay closed before Allow");
    let request = events.iter().find_map(|e| match e {
        ChatEvent::SiteRequest { hand_id, host, url, channel, .. } => Some((*hand_id, host.clone(), url.clone(), channel.clone())),
        _ => None,
    });
    let (hand_id, host, page_url, channel) = request.expect("SiteRequest event with Allow button data");
    assert_eq!(hand_id, dev.id);
    assert_eq!(host, "notallowed.example");
    assert_eq!(page_url, "https://notallowed.example/start");
    assert_eq!(channel, "general");
    let ask = events
        .iter()
        .find_map(|e| match e {
            ChatEvent::Message { message, .. } if message.role == "hand" => Some(message.clone()),
            _ => None,
        })
        .expect("the app posts a short ask line in the hand's voice");
    assert!(ask.content.to_lowercase().contains("notallowed.example"), "{}", ask.content);
    assert!(ask.content.to_lowercase().contains("allow"), "{}", ask.content);

    // Nothing was allowed or opened yet.
    assert!(load_state(&dir).unwrap().allowed_sites.iter().all(|s| s.host != host));
    let mut allow_driver = page.clone();
    let state = allow_page_site(&dir, hand_id, &channel, &page_url, "Alex Rivera", &mut allow_driver).unwrap();
    assert!(state.allowed_sites.iter().any(|s| s.host == host), "Allow adds the site");
    assert_eq!(page.opened(), vec!["https://notallowed.example/start".to_string()]);
    let last = state.messages.iter().rev().find(|m| m.role == "hand").unwrap();
    assert!(last.tools.iter().any(|t| t.kind == "page" && t.label.contains("notallowed.example")), "{:?}", last.tools);
    // The screenshot from the allowed open is real on disk.
    let root = dev_root(&dir, &dev);
    assert!(std::fs::read_dir(root.join("screenshots")).unwrap().flatten().count() >= 1);
}

/* --------------------------------------------------- Start fresh / backup */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn start_fresh_keeps_key_and_model_settings_and_makes_backup_first() {
    let dir = temp_dir("fresh");
    create_company_with_owner(&dir, "Acme Studio", "We design brands.", "Invoices", "Alex Rivera").unwrap();
    let dev = hire_dev(&dir, "Dev");
    let conn = open_db(&dir).unwrap();
    write_my_file(&conn, &dev, &serde_json::json!({"path": "index.html", "content": "<h1>Old site</h1>"})).unwrap();
    let _ = roster_core::tools::dispatch_tool(&conn, &dev, "add_job", &serde_json::json!({"title": "Old job"}));
    let _ = roster_core::tools::dispatch_tool(&conn, &dev, "add_job", &serde_json::json!({"title": "Old job two"}));
    let _ = roster_core::playbooks::allow_site(&dir, "example.com");
    let old_backups = std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("roster-backup-")).count();
    assert_eq!(old_backups, 0);

    // A mock provider at the URL the company already uses.
    let (url, bodies) = spawn_mock(vec![text_reply("Fresh start, and I can still answer with the saved key.")]).await;
    point_at(&dir, url, "sk-keep-this-key");
    let before = load_settings(&conn).unwrap();
    let folder_before = dir.clone();

    // Wrong confirmation refuses and deletes nothing.
    let refused = start_fresh(&dir, "yes").unwrap_err();
    assert!(refused.contains("type start fresh"), "{refused}");
    assert_eq!(load_state(&dir).unwrap().hands.len(), 1);
    assert_eq!(std::fs::read_dir(&dir).unwrap().flatten().filter(|e| e.file_name().to_string_lossy().starts_with("roster-backup-")).count(), 0);

    let result = start_fresh(&dir, "start fresh").unwrap();
    let backup = PathBuf::from(&result.backup_path);
    assert!(backup.is_file(), "backup zip exists on disk");
    assert!(backup.file_name().unwrap().to_string_lossy().starts_with("roster-backup-"));
    assert!(backup.file_name().unwrap().to_string_lossy().ends_with(".zip"));
    assert_eq!(backup.parent().unwrap(), folder_before.as_path());
    assert!(backup.metadata().unwrap().len() > 0);
    let db_backup = backup.with_extension("db");
    assert!(db_backup.is_file(), "the SQLite backup stays next to the zip");
    assert!(roster_core::backup::zip_names(&backup).unwrap().iter().any(|n| n == "roster.db"));
    // The database snapshot inside the zip holds the old data that was cleared.
    let restore_db = dir.join("restored-for-test.db");
    roster_core::backup::restore_zip_entry(&backup, "roster.db", &restore_db).unwrap();
    let backup_conn = rusqlite::Connection::open(&restore_db).unwrap();
    let old_hands: i64 = backup_conn.query_row("SELECT COUNT(*) FROM hands", [], |r| r.get(0)).unwrap();
    let old_jobs: i64 = backup_conn.query_row("SELECT COUNT(*) FROM jobs", [], |r| r.get(0)).unwrap();
    assert_eq!(old_hands, 1);
    assert_eq!(old_jobs, 2);
    drop(backup_conn);
    let _ = std::fs::remove_file(&restore_db);

    // Company name kept; model settings kept exactly.
    let after = load_state(&dir).unwrap();
    assert_eq!(after.company.name, "Acme Studio");
    assert_eq!(after.settings.base_url, before.base_url);
    assert_eq!(after.settings.model, "house-model");
    assert_eq!(after.settings.api_key, "sk-keep-this-key");
    assert_eq!(after.settings.spend_cap_usd, before.spend_cap_usd);
    assert_eq!(after.settings.price_in_per_mtok, before.price_in_per_mtok);
    assert_eq!(after.settings.price_out_per_mtok, before.price_out_per_mtok);

    // Tables cleared, one audit row that says where the backup is.
    for table in [
        "hands", "jobs", "messages", "job_comments", "job_files", "approvals", "approval_log", "incidents",
        "machines", "playbooks", "playbook_runs", "allowed_sites", "notifications", "candidates",
        "owner_asks", "sales_contacts", "sales_deals", "support_tickets",
        "finance_spend", "finance_invoices", "ops_suppliers", "ops_orders", "ops_schedules",
    ] {
        let count: i64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0)).unwrap();
        assert_eq!(count, 0, "{table} should be empty after Start fresh");
    }
    let audit_rows: Vec<(String, String)> = conn
        .prepare("SELECT action, summary FROM audit_log ORDER BY id")
        .unwrap()
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .unwrap()
        .flatten()
        .collect();
    assert_eq!(audit_rows.len(), 1, "one audit row after Start fresh: {audit_rows:?}");
    assert_eq!(audit_rows[0].0, "start_fresh");
    assert!(audit_rows[0].1.contains("roster-backup-"), "audit row says where the backup is: {:?}", audit_rows[0]);
    // Only the default handbook sections ("How hands talk" and "How a real
    // company looks") may return on the next open.
    let leftover_rules: Vec<String> = conn
        .prepare("SELECT source FROM rules")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .flatten()
        .collect();
    assert!(
        leftover_rules
            .iter()
            .all(|s| s == "How hands talk" || s == "How a real company looks"),
        "unexpected rules after fresh: {leftover_rules:?}"
    );
    assert!(after.machines.is_empty());
    assert!(!after.messages.iter().any(|m| m.content.contains("Old site")));

    // Old machine files are gone after fresh (new hands start empty).
    let old_root = dir.join("hands");
    assert!(!old_root.exists() || std::fs::read_dir(&old_root).unwrap().flatten().count() == 0);

    // The app still answers a model call without re-entering the key.
    let fresh_dev = hire_dev(&dir, "Dev");
    let events = send_with_driver(&dir, "general", "@Dev say hello", Some(vec![fresh_dev.id]), None).await;
    assert!(!events.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "{events:?}");
    let state = load_state(&dir).unwrap();
    let reply = state.messages.iter().rev().find(|m| m.role == "hand").expect("model reply saved");
    assert!(reply.content.contains("saved key"), "{}", reply.content);
    let request = bodies.lock().unwrap()[0].clone();
    assert!(request.to_lowercase().contains("authorization: bearer sk-keep-this-key"), "key was reused without re-entering: {request}");
    // The fresh hand has a real working folder and an empty machine.
    let root = dev_root(&dir, &fresh_dev);
    assert!(root.is_dir(), "new hand machine folder exists");
    assert_eq!(std::fs::read_dir(&root).unwrap().flatten().count(), 0);
}
