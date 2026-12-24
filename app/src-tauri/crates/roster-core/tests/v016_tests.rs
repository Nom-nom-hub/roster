//! v0.0.16 regression tests: a turn never ends on silence or the raw
//! "empty reply" error, and after a file write the hand states the real path.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "roster-v016-{label}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn data(value: serde_json::Value) -> String {
    format!("data: {}\n\n", value)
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

fn tool_reply(name: &str, arguments: &serde_json::Value) -> Vec<String> {
    let args = arguments.to_string();
    vec![
        data(serde_json::json!({
            "choices": [{"delta": {"tool_calls": [{"index": 0, "id": "call_1", "type": "function", "function": {"name": name, "arguments": args}}]}}]
        })),
        "data: [DONE]\n\n".to_string(),
    ]
}

fn text_reply(text: &str) -> Vec<String> {
    vec![
        data(serde_json::json!({"choices": [{"delta": {"content": text}}]})),
        "data: [DONE]\n\n".to_string(),
    ]
}

fn empty_reply() -> Vec<String> {
    vec!["data: [DONE]\n\n".to_string()]
}

async fn send_turn(dir: &Path, channel: &str, text: &str) -> Vec<ChatEvent> {
    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink: EventSink = {
        let events = events.clone();
        Arc::new(move |event| events.lock().unwrap().push(event))
    };
    send_message_with_driver(
        dir.to_path_buf(),
        channel.to_string(),
        text.to_string(),
        format!("v016-{}", std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()),
        sink,
        CancellationToken::new(),
        None,
        None,
    )
    .await;
    let list = events.lock().unwrap().clone();
    list
}

fn hand_messages(events: &[ChatEvent]) -> Vec<Message> {
    events
        .iter()
        .filter_map(|event| match event {
            ChatEvent::Message { message, .. } if message.role == "hand" => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn error_messages(events: &[ChatEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            ChatEvent::Error { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn company(label: &str) -> (PathBuf, Hand, PathBuf) {
    let dir = temp_dir(label);
    create_company_with_owner(&dir, "Pass Co", "Tiny studio.", "Small pages.", "Alex Rivera").unwrap();
    let role = CustomRoleInput {
        title: "Developer".to_string(),
        dept: "Engineering".to_string(),
        duties: vec!["Build small pages.".to_string()],
        tone: "blue".to_string(),
        tools: Vec::new(),
    };
    let state = hire_hand_with_role(&dir, "Dev", "", "", Some(&role)).unwrap();
    let dev = state.hands.into_iter().find(|h| h.name == "Dev").unwrap();
    let root = PathBuf::from(
        state
            .machines
            .iter()
            .find(|m| m.hand_id == dev.id)
            .expect("dev machine")
            .path
            .clone(),
    );
    (dir, dev, root)
}

async fn point(dir: &Path, base_url: String) {
    save_settings(
        dir,
        &SettingsInput {
            base_url,
            model: "mock".to_string(),
            api_key: "test-key".to_string(),
            spend_cap_usd: 5.0,
            price_in_per_mtok: 0.0,
            price_out_per_mtok: 0.0,
        },
    )
    .unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn turns_never_end_on_silence_or_raw_empty_reply_and_state_real_paths() {
    std::env::set_var("ROSTER_MODEL_MAX_TOKENS", "300");
    std::env::set_var("ROSTER_MODEL_MAX_CALLS", "30");
    std::env::set_var("ROSTER_SLOW_MS", "600000");
    std::env::set_var("ROSTER_HAND_BUDGET_MS", "60000");
    std::env::remove_var("ROSTER_MODEL_MAX_TOOL_ROUNDS");

    /* 1. Tool rounds run out after a write: plain line with progress + real path. */
    {
        let (dir, dev, root) = company("rounds");
        let mock = spawn_mock(vec![tool_reply(
            "write_my_file",
            &serde_json::json!({"path": "index.html", "content": "<h1>Hello</h1>"}),
        )])
        .await;
        point(&dir, mock).await;
        std::env::set_var("ROSTER_MODEL_MAX_TOOL_ROUNDS", "1");
        let events = send_turn(&dir, &format!("hand-{}", dev.id), "Write index.html in your folder.").await;
        assert!(error_messages(&events).is_empty(), "no raw error: {:?}", error_messages(&events));
        let messages = hand_messages(&events);
        assert_eq!(messages.len(), 1, "one plain line is posted");
        let text = &messages[0].content;
        let path = std::fs::canonicalize(root.join("index.html")).unwrap();
        let path_text = path.to_string_lossy().replace('\\', "/");
        assert!(root.join("index.html").is_file(), "file exists on disk");
        assert!(
            text.replace('\\', "/").to_lowercase().contains(&path_text.to_lowercase()),
            "fallback names the real path {path_text}: {text}"
        );
        assert!(text.to_lowercase().contains("got to") || text.to_lowercase().contains("step limit"), "fallback says where it got to: {text}");
        assert!(!text.to_lowercase().contains("empty reply"), "no raw empty reply wording");
        std::env::remove_var("ROSTER_MODEL_MAX_TOOL_ROUNDS");
    }

    /* 2. Empty reply after tools: fallback with progress + real path, no error. */
    {
        let (dir, dev, root) = company("empty-tools");
        let mock = spawn_mock(vec![
            tool_reply("write_my_file", &serde_json::json!({"path": "final.html", "content": "<h1>Final</h1>"})),
            empty_reply(),
        ])
        .await;
        point(&dir, mock).await;
        let events = send_turn(&dir, &format!("hand-{}", dev.id), "Write final.html in your folder.").await;
        assert!(error_messages(&events).is_empty(), "no raw empty reply error: {:?}", error_messages(&events));
        let messages = hand_messages(&events);
        assert_eq!(messages.len(), 1, "one plain fallback line is posted, not silence");
        let text = &messages[0].content;
        let path = std::fs::canonicalize(root.join("final.html")).unwrap();
        let path_text = path.to_string_lossy().replace('\\', "/");
        assert!(text.replace('\\', "/").to_lowercase().contains(&path_text.to_lowercase()), "fallback names path: {text}");
        assert!(text.to_lowercase().contains("got to"), "fallback says where it got to: {text}");
        assert!(root.join("final.html").is_file());
    }

    /* 3. Empty reply with no tools: a plain line in the hand's voice, no error. */
    {
        let (dir, dev, _root) = company("empty");
        let mock = spawn_mock(vec![empty_reply()]).await;
        point(&dir, mock).await;
        let events = send_turn(&dir, &format!("hand-{}", dev.id), "Say something.").await;
        assert!(error_messages(&events).is_empty(), "empty reply never reaches chat as an error: {:?}", error_messages(&events));
        let messages = hand_messages(&events);
        assert_eq!(messages.len(), 1, "a plain line is posted instead of silence");
        assert_eq!(messages[0].content, roster_core::chat::voice_failure_line(&dev));
        assert!(!messages[0].content.to_lowercase().contains("empty reply"));
    }

    /* 4. Normal reply that forgets the path gets the real path appended in one line. */
    {
        let (dir, dev, root) = company("path");
        let mock = spawn_mock(vec![
            tool_reply("write_my_file", &serde_json::json!({"path": "site/index.html", "content": "<h1>Site</h1>"})),
            text_reply("Done, I created the page."),
        ])
        .await;
        point(&dir, mock).await;
        let events = send_turn(&dir, &format!("hand-{}", dev.id), "Write site/index.html and tell me about it.").await;
        assert!(error_messages(&events).is_empty(), "no error: {:?}", error_messages(&events));
        let messages = hand_messages(&events);
        assert_eq!(messages.len(), 1);
        let text = &messages[0].content;
        let path = std::fs::canonicalize(root.join("site").join("index.html")).unwrap();
        let path_text = path.to_string_lossy().replace('\\', "/");
        let has_path_line = text
            .lines()
            .any(|line| line.replace('\\', "/").to_lowercase().contains(&path_text.to_lowercase()) && line.starts_with("File:"));
        assert!(has_path_line, "real path is stated on its own line: {text}");
        assert!(path.is_file(), "file exists on disk");
    }
}
