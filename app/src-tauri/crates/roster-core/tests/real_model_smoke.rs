//! Real model smoke checks. This test is ignored by the normal test run and
//! runs only in the "Real model smoke" GitHub Actions job with ROSTER_TEST_KEY.
//! It uses short prompts, caps reply tokens at 300, and can spend at most 6
//! model calls across all three checks.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-real-smoke-{label}-{}-{}-{}",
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

fn hire_dev(dir: &Path, name: &str) -> Hand {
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

fn point_at(dir: &Path, base_url: String, api_key: &str) -> SettingsInput {
    let input = SettingsInput {
        base_url,
        model: std::env::var("ROSTER_TEST_MODEL").unwrap_or_else(|_| "gpt-oss:20b".to_string()),
        api_key: api_key.to_string(),
        spend_cap_usd: 5.0,
        price_in_per_mtok: 0.0,
        price_out_per_mtok: 0.0,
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

async fn send_turn(
    dir: &Path,
    channel: &str,
    text: &str,
    recipients: Option<Vec<i64>>,
) -> Vec<ChatEvent> {
    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let sink: EventSink = {
        let events = events.clone();
        Arc::new(move |event| events.lock().unwrap().push(event))
    };
    send_message_with_driver(
        dir.to_path_buf(),
        channel.to_string(),
        text.to_string(),
        format!("smoke-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
        sink,
        CancellationToken::new(),
        recipients,
        None,
    )
    .await;
    let list = events.lock().unwrap().clone();
    list
}

fn hand_messages(events: &[ChatEvent]) -> Vec<Message> {
    let mut out = Vec::new();
    for event in events {
        if let ChatEvent::Message { message, .. } = event {
            if message.role == "hand" {
                out.push(message.clone());
            }
        }
    }
    out
}

fn transcript(events: &[ChatEvent]) -> String {
    let mut out = String::new();
    for event in events {
        match event {
            ChatEvent::Tool {
                hand_name,
                summary,
                ..
            } => out.push_str(&format!("  [tool {hand_name}] {summary}\n")),
            ChatEvent::Message { message, .. } if message.role == "hand" => {
                out.push_str(&format!("  [{}] {}\n", message.author, message.content));
                for tool in &message.tools {
                    if tool.kind == "note" {
                        out.push_str(&format!("    (note: {})\n", tool.label));
                    }
                }
            }
            ChatEvent::Error { message, .. } => out.push_str(&format!("  [error] {message}\n")),
            ChatEvent::SiteRequest { host, .. } => out.push_str(&format!("  [allow card] {host}\n")),
            _ => {}
        }
    }
    out
}

fn errors(events: &[ChatEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            ChatEvent::Error { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn walk_files(dir: &Path, out: &mut Vec<(String, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return; };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue; };
        if kind.is_dir() {
            walk_files(&path, out);
        } else if kind.is_file() {
            let rel = path
                .strip_prefix(dir)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((rel, size));
        }
    }
}

fn machine_files(dir: &Path) -> Vec<(String, u64)> {
    let mut out = Vec::new();
    walk_files(dir, &mut out);
    out.sort();
    out
}

fn lower_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

fn first_sentence(text: &str) -> String {
    let mut end = text.len();
    for (i, ch) in text.char_indices() {
        if ch == '.' || ch == '!' || ch == '?' || ch == '\n' {
            end = i;
            break;
        }
    }
    text[..end].trim().to_string()
}

fn opening_key(text: &str) -> String {
    lower_words(&first_sentence(text)).join(" ")
}

fn jaccard(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let set_a: HashSet<&String> = a.iter().collect();
    let set_b: HashSet<&String> = b.iter().collect();
    let inter = set_a.intersection(&set_b).count() as f64;
    let union = set_a.union(&set_b).count() as f64;
    if union == 0.0 { 0.0 } else { inter / union }
}

fn sentences(text: &str) -> Vec<String> {
    text.split(|c| c == '.' || c == '!' || c == '?' || c == '\n')
        .map(|part| lower_words(part).join(" "))
        .filter(|part| part.split(' ').count() >= 4)
        .collect()
}

fn fail(check: &str, reason: &str, transcript: &str) -> ! {
    panic!(
        "{check} check failed: {reason}\nModel calls used: {}/6\nTranscript:\n{transcript}",
        roster_core::provider::model_call_count()
    );
}

fn assert_budget_left(check: &str) {
    if roster_core::provider::model_call_count() >= 6 {
        panic!(
            "{check} check failed: the 6 model call budget is already used up before this check could run.\nTranscript: (no call made)"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only with ROSTER_TEST_KEY in the Real model smoke job"]
async fn real_model_smoke() {
    let key = match std::env::var("ROSTER_TEST_KEY") {
        Ok(value) if !value.trim().is_empty() => value,
        _ => {
            println!("Real model smoke skipped: ROSTER_TEST_KEY is not set.");
            return;
        }
    };
    let base_url = std::env::var("ROSTER_TEST_BASE_URL")
        .unwrap_or_else(|_| "https://ollama.com/v1".to_string());
    let model = std::env::var("ROSTER_TEST_MODEL").unwrap_or_else(|_| "gpt-oss:20b".to_string());

    std::env::set_var("ROSTER_MODEL_MAX_TOKENS", "300");
    std::env::set_var("ROSTER_MODEL_MAX_CALLS", "6");
    std::env::set_var("ROSTER_MODEL_TIMEOUT_MS", "90000");
    std::env::set_var("ROSTER_SLOW_MS", "600000");
    std::env::set_var("ROSTER_HAND_BUDGET_MS", "120000");
    roster_core::provider::reset_model_call_count();

    println!(
        "Real model smoke: model={model}, base_url={base_url}, secret=set, max_tokens=300, max_calls=6"
    );

    let dir = temp_dir("company");
    create_company_with_owner(
        &dir,
        "Smoke Co",
        "A tiny studio for smoke checks.",
        "Small web pages.",
        "Alex Rivera",
    )
    .unwrap();
    let dev = hire_dev(&dir, "Dev");
    let finance_state = hire_hand_with_role(&dir, "Iris Vale", "finance", "", None).unwrap();
    let finance = finance_state.hands.into_iter().find(|h| h.name == "Iris Vale").unwrap();
    let support_state = hire_hand_with_role(&dir, "Milo Grant", "support", "", None).unwrap();
    let support = support_state.hands.into_iter().find(|h| h.name == "Milo Grant").unwrap();
    point_at(&dir, base_url.clone(), &key);

    let state = load_state(&dir).unwrap();
    let dev_machine = state.machines.iter().find(|m| m.hand_id == dev.id).unwrap();
    let folder_label = dev_machine.folder_name.clone();
    let dev_root = PathBuf::from(&dev_machine.path);
    println!("Dev machine folder: {folder_label}");

    /* ------------------------------------------------------------ Ability */
    assert_budget_left("Ability");
    std::env::set_var("ROSTER_MODEL_MAX_TOOL_ROUNDS", "1");
    println!("\n=== Ability check (direct chat) ===");
    let ability_prompt = "Answer in one short line with no tool call: do you have a browser, your own machine and a folder? Name them.";
    println!("Owner: {ability_prompt}");
    let events = send_turn(&dir, &format!("hand-{}", dev.id), ability_prompt, None).await;
    let text = transcript(&events);
    print!("{text}");
    println!("Model calls used after Ability: {}", roster_core::provider::model_call_count());
    let errs = errors(&events);
    if !errs.is_empty() {
        fail("Ability", &format!("the model call reported an error: {}", errs.join("; ")), &text);
    }
    let replies = hand_messages(&events);
    let Some(reply) = replies.last() else {
        fail("Ability", "the hand posted no answer.", &text);
    };
    if reply.content.trim() == roster_core::chat::MODEL_FAILED_LINE || reply.content.trim().is_empty() {
        fail("Ability", "the hand posted the model failed line or an empty answer.", &text);
    }
    let answer = reply.content.to_lowercase().replace('\\', "/");
    let folder_lower = folder_label.to_lowercase();
    let named_browser = answer.contains("browser");
    let named_machine = answer.contains("machine");
    let named_folder = answer.contains(&folder_lower);
    let deny_phrases = [
        "no browser",
        "no internet",
        "no tools",
        "no access to the internet",
        "don't have a browser",
        "do not have a browser",
        "don't have tools",
        "do not have tools",
        "don't have internet",
        "do not have internet",
        "don't have access to the internet",
        "do not have access to the internet",
        "cannot browse",
        "can't browse",
        "cannot access the internet",
        "can't access the internet",
    ];
    let denied = deny_phrases.iter().find(|phrase| answer.contains(*phrase));
    if !named_browser || !named_machine || !named_folder || denied.is_some() {
        let mut reasons = Vec::new();
        if !named_browser { reasons.push("it did not name the browser".to_string()); }
        if !named_machine { reasons.push("it did not name the machine".to_string()); }
        if !named_folder { reasons.push(format!("it did not name its folder ({folder_label})")); }
        if let Some(phrase) = denied { reasons.push(format!("it claimed \"{phrase}\"")); }
        fail("Ability", &reasons.join("; "), &text);
    }
    println!("Ability PASS: browser, machine and folder named; no denial.");

    /* --------------------------------------------------------------- Work */
    assert_budget_left("Work");
    std::env::set_var("ROSTER_MODEL_MAX_TOOL_ROUNDS", "2");
    println!("\n=== Work check (Dev hand, direct chat) ===");
    let work_prompt = "build me a one page site with a picture in your folder and tell me the path";
    println!("Owner: {work_prompt}");
    let before_files = machine_files(&dev_root);
    let events = send_turn(&dir, &format!("hand-{}", dev.id), work_prompt, None).await;
    let text = transcript(&events);
    print!("{text}");
    println!("Model calls used after Work: {}", roster_core::provider::model_call_count());
    let file_tools: Vec<String> = events
        .iter()
        .filter_map(|event| match event {
            ChatEvent::Tool { kind, summary, .. } if kind == "file" => Some(summary.clone()),
            _ => None,
        })
        .collect();
    let after_files = machine_files(&dev_root);
    let before_set: HashSet<String> = before_files.iter().map(|(name, _)| name.clone()).collect();
    let created: Vec<(String, u64)> = after_files
        .into_iter()
        .filter(|(name, size)| !before_set.contains(name) && !name.starts_with("screenshots/") && *size > 0)
        .collect();
    if file_tools.is_empty() {
        fail("Work", "the model did not call a file tool (kind=file).", &text);
    }
    if created.is_empty() {
        fail(
            "Work",
            &format!(
                "the file tools ran, but no new non-empty file exists on disk in {}",
                dev_root.display()
            ),
            &text,
        );
    }
    println!(
        "Work PASS: file tools called ({:?}); real files on disk: {:?}",
        file_tools,
        created.iter().map(|(name, size)| format!("{name} ({size} bytes)")).collect::<Vec<_>>()
    );

    /* --------------------------------------------------------------- Room */
    assert_budget_left("Room");
    std::env::set_var("ROSTER_MODEL_MAX_TOOL_ROUNDS", "1");
    println!("\n=== Room check (three hands in #general) ===");
    let room_prompt = "@Dev anyone want to get fired?";
    println!("Owner: {room_prompt}");
    let events = send_turn(
        &dir,
        "general",
        room_prompt,
        Some(vec![dev.id, finance.id, support.id]),
    )
    .await;
    let text = transcript(&events);
    print!("{text}");
    println!("Model calls used after Room: {}", roster_core::provider::model_call_count());
    let errs = errors(&events);
    if !errs.is_empty() {
        fail("Room", &format!("the room reported errors: {}", errs.join("; ")), &text);
    }
    let posted = hand_messages(&events);
    let fallback_markers = [
        "answer didn't come through",
        "answer did not arrive",
        "reply got lost",
        "no answer came back",
        "words didn't load",
        "my answer didn't come through",
    ];
    if let Some(bad) = posted.iter().find(|m| {
        let lower = m.content.to_lowercase();
        lower == roster_core::chat::MODEL_FAILED_LINE || fallback_markers.iter().any(|marker| lower.contains(marker))
    }) {
        fail("Room", &format!("a hand posted a model failure fallback instead of an answer: \"{}\"", bad.content), &text);
    }
    let mut first_by_hand: HashMap<i64, Message> = HashMap::new();
    for message in &posted {
        if let Some(id) = message.hand_id {
            first_by_hand.entry(id).or_insert_with(|| message.clone());
        }
    }
    let wanted_ids = [dev.id, finance.id, support.id];
    let missing: Vec<String> = wanted_ids
        .iter()
        .filter(|id| !first_by_hand.contains_key(id))
        .map(|id| id.to_string())
        .collect();
    if !missing.is_empty() {
        fail(
            "Room",
            &format!(
                "not all three hands answered: got {} of 3 hand messages (missing hand ids {}).",
                first_by_hand.len(),
                missing.join(", ")
            ),
            &text,
        );
    }
    let ordered: Vec<&Message> = posted
        .iter()
        .filter(|m| m.role == "hand")
        .collect();
    let first_posted_id = ordered
        .first()
        .and_then(|m| m.hand_id)
        .ok_or_else(|| "no hand messages".to_string());
    let first_posted_id = match first_posted_id {
        Ok(id) => id,
        Err(reason) => fail("Room", &reason, &text),
    };
    if first_posted_id != dev.id {
        let name = ordered
            .first()
            .map(|m| m.author.clone())
            .unwrap_or_else(|| "unknown".to_string());
        fail(
            "Room",
            &format!("the addressed hand (Dev) did not answer first; {name} posted first."),
            &text,
        );
    }
    let lines: Vec<&Message> = wanted_ids
        .iter()
        .filter_map(|id| first_by_hand.get(id))
        .collect();
    for i in 0..lines.len() {
        for j in (i + 1)..lines.len() {
            let a = opening_key(&lines[i].content);
            let b = opening_key(&lines[j].content);
            if a == b {
                fail(
                    "Room",
                    &format!(
                        "{} and {} share the same opening sentence: \"{}\"",
                        lines[i].author, lines[j].author, first_sentence(&lines[i].content)
                    ),
                    &text,
                );
            }
            let wa = lower_words(&lines[i].content);
            let wb = lower_words(&lines[j].content);
            let sim = jaccard(&wa, &wb);
            let shared_sentence = sentences(&lines[i].content)
                .iter()
                .any(|sentence| sentences(&lines[j].content).iter().any(|other| other == sentence));
            if sim >= 0.6 || shared_sentence {
                fail(
                    "Room",
                    &format!(
                        "{} and {} post the same point (word overlap {:.2}).",
                        lines[i].author, lines[j].author, sim
                    ),
                    &text,
                );
            }
        }
    }
    println!("Room PASS: Dev answered first, distinct openings, distinct points.");

    let used = roster_core::provider::model_call_count();
    if used > 6 {
        panic!("Real model smoke failed: used {used} model calls, more than the limit of 6.");
    }
    println!("\nReal model smoke PASS: all three checks passed using {used} model calls (limit 6).");
}

// Keep the mock helpers compiled and checked without running in this test.
#[allow(dead_code)]
async fn _mock_assertions() {
    let (url, bodies) = spawn_mock(vec![vec![data(serde_json::json!({"choices":[{"delta":{"content":"ok"}}]})), "data: [DONE]\n\n".to_string()]]).await;
    assert!(url.starts_with("http://"));
    assert!(bodies.lock().unwrap().is_empty());
    let _ = Duration::from_secs(1);
}
