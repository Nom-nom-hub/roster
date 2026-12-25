use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use roster_core::chat::{looks_like_instruction, system_prompt, MODEL_FAILED_LINE};
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_company() -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v004-test-{}-{}-{}",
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
    let dir = temp_company();
    create_company(&dir, "Acme Studio", "We design brands for small shops.", "Invoices and follow-ups").unwrap();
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

async fn spawn_mock(responses: Vec<Vec<String>>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let bodies: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
    let seen = bodies.clone();
    tokio::spawn(async move {
        for parts in responses {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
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

fn collect_events() -> (Arc<Mutex<Vec<ChatEvent>>>, EventSink) {
    let store = Arc::new(Mutex::new(Vec::new()));
    let clone = store.clone();
    let sink: EventSink = Arc::new(move |event| {
        clone.lock().unwrap().push(event);
    });
    (store, sink)
}

async fn send(dir: &std::path::Path, text: &str) {
    let (_events, sink) = collect_events();
    send_message(
        dir.to_path_buf(),
        "general".to_string(),
        text.to_string(),
        "req-v004".to_string(),
        sink,
        CancellationToken::new(),
    )
    .await;
}

fn hand_messages(dir: &std::path::Path) -> Vec<Message> {
    load_state(dir)
        .unwrap()
        .messages
        .into_iter()
        .filter(|m| m.channel == "general" && m.role == "hand")
        .collect()
}

/* ------------------------------------------------- 1. instruction nudge */

#[test]
fn instruction_detection_reads_commands_and_ignores_questions() {
    for instruction in [
        "hire a new hand",
        "add a job to call the supplier",
        "work your board",
        "@Mara Chen move job 3 to done",
        "please send the update",
        "can you hire a new hand",
    ] {
        assert!(looks_like_instruction(instruction), "should be an instruction: {instruction}");
    }
    for question in ["can you hire bots?", "what is on the board?", "hello", "thanks", "everyone here?"] {
        assert!(!looks_like_instruction(question), "should not be an instruction: {question}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn instruction_with_words_only_reply_gets_one_nudge_then_a_tool_call() {
    let dir = new_company();
    hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();

    let (url, bodies) = spawn_mock(vec![
        text_reply("Which job should I add?"),
        tool_reply("add_job", &serde_json::json!({"title": "Call the supplier"})),
        text_reply("Added job #1 Call the supplier and it is open on the board."),
    ])
    .await;
    point_at(&dir, url);
    send(&dir, "add a job to call the supplier").await;

    let state = load_state(&dir).unwrap();
    assert_eq!(state.jobs.len(), 1, "the tool call must create the job");
    assert_eq!(state.jobs[0].title, "Call the supplier");
    let hand = hand_messages(&dir);
    assert_eq!(hand.len(), 1);
    assert!(hand[0].content.contains("Added job #1"), "unexpected reply: {}", hand[0].content);
    assert!(!hand[0].content.contains("Which job should I add?"), "the words-only reply is replaced after the nudge");
    let seen = bodies.lock().unwrap();
    assert_eq!(seen.len(), 3, "words round, nudge round, then the reply");
    assert!(
        seen[1].contains("The owner gave you an instruction. Do it now with your tools."),
        "the nudge must be sent to the model"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------- 2. hire a hand acts at once */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hire_a_hand_with_no_role_reaches_a_card() {
    let dir = new_company();
    hire_hand(&dir, "Nova Reed", "sales", "").unwrap();

    let (url, bodies) = spawn_mock(vec![
        // Round 1: the model only asks a question. The nudge pushes it on.
        text_reply("Which role fits?"),
        // Round 2: pick a role from the board and open the candidate.
        tool_reply(
            "open_candidate",
            &serde_json::json!({"position": "support", "reason": "Customer messages pile up while I chase quotes."}),
        ),
        // Round 3: first interview question; the candidate answers (round 4).
        tool_reply(
            "ask_candidate",
            &serde_json::json!({"candidate": 1, "question": "How do you handle an upset customer?"}),
        ),
        text_reply("I would listen first, fix the real problem and keep the reply calm."),
        // Round 4: second interview question; the candidate answers (round 6).
        tool_reply(
            "ask_candidate",
            &serde_json::json!({"candidate": 1, "question": "What do you check before a refund?"}),
        ),
        text_reply("I check the order, the policy and the amount before I suggest a refund."),
        // Round 5: propose the hire. With no Chief of Staff this goes straight to the owner as a card.
        tool_reply(
            "propose_hire",
            &serde_json::json!({"candidate": 1, "name": "Theo Park", "why": "Keeps customer replies calm and on time."}),
        ),
        // Round 6: the final report.
        text_reply("I opened a Support candidate and sent the owner the hire card for Theo Park."),
    ])
    .await;
    point_at(&dir, url);
    send(&dir, "hire a new hand").await;

    let seen = bodies.lock().unwrap();
    assert_eq!(seen.len(), 8, "nudge, open, two interviews with answers, propose, final reply");
    assert!(
        seen[0].contains("The owner asked for a hand without naming a role"),
        "the turn tells the hand to pick the role itself"
    );
    assert!(
        seen[1].contains("The owner gave you an instruction. Do it now with your tools."),
        "a words-only answer to hire is nudged once"
    );
    let state = load_state(&dir).unwrap();
    assert_eq!(state.hands.len(), 1, "a card is not a hand yet");
    assert_eq!(state.approvals.len(), 1, "the hire reaches one approval card");
    let card = state.approvals[0].clone();
    assert_eq!(card.kind, "hire");
    assert_eq!(card.status, "pending");
    assert_eq!(card.title, "Hire Theo Park as Support");
    let draft = card.hire.clone().unwrap();
    assert_eq!(draft.interview.len(), 2, "the candidate was asked two short questions");
    assert_eq!(draft.interview[0].question, "How do you handle an upset customer?");
    assert_eq!(draft.interview[1].question, "What do you check before a refund?");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------------ 3. hard model timeout */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hanging_model_call_times_out_and_posts_the_plain_line() {
    let dir = new_company();
    hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        if let Ok((mut socket, _)) = listener.accept().await {
            let _ = read_full_request(&mut socket).await;
            // Hold the connection open without sending a single byte.
            tokio::time::sleep(Duration::from_secs(8)).await;
            let _ = socket.shutdown().await;
        }
    });
    point_at(&dir, format!("http://{addr}/v1"));

    std::env::set_var("ROSTER_MODEL_TIMEOUT_MS", "1200");
    let run = async {
        let (events, sink) = collect_events();
        let started = Instant::now();
        send_message(
            dir.clone(),
            "general".to_string(),
            "can you hire bots?".to_string(),
            "req-hang".to_string(),
            sink,
            CancellationToken::new(),
        )
        .await;
        (events, started.elapsed())
    };
    let (events, elapsed) = run.await;
    std::env::remove_var("ROSTER_MODEL_TIMEOUT_MS");

    // One timeout, then one silent retry, then the plain line.
    assert!(elapsed < Duration::from_secs(10), "the model call must time out quickly, even with the silent retry, took {elapsed:?}");
    let list = events.lock().unwrap().clone();
    assert!(
        list.iter().any(|e| matches!(e, ChatEvent::Message { message, .. } if message.content == MODEL_FAILED_LINE)),
        "the plain line is posted in the channel"
    );
    assert!(
        list.iter().any(|e| matches!(e, ChatEvent::TurnEnd { hand_id, .. } if *hand_id == 1)),
        "the thinking spinner is cleared with TurnEnd"
    );
    assert!(matches!(list.last(), Some(ChatEvent::Done { request_id }) if request_id == "req-hang"));
    assert!(!list.iter().any(|e| matches!(e, ChatEvent::Error { .. })), "no extra error bubble for a model timeout");
    let hand = hand_messages(&dir);
    assert_eq!(hand.len(), 1);
    assert_eq!(hand[0].content, "I could not finish that. Try again.");
    assert_eq!(MODEL_FAILED_LINE, "I could not finish that. Try again.");
    let _ = std::fs::remove_dir_all(&dir);
}

/* --------------------------------------------------- 4. custom roles */

#[test]
fn custom_role_is_created_from_the_hire_dialog_and_shows_on_hand_and_board() {
    let dir = new_company();
    let role = CustomRoleInput {
        title: "Developer".to_string(),
        dept: "Engineering".to_string(),
        duties: vec!["Build the desktop app.".to_string(), "Fix bugs the team finds.".to_string()],
        tone: "blue".to_string(),
        tools: vec!["add_job".to_string(), "move_job".to_string(), "list_board".to_string(), "open_candidate".to_string()],
    };
    let state = hire_hand_with_role(&dir, "Rae Lin", "", "", Some(&role)).unwrap();
    let hand = state.hands[0].clone();
    assert_eq!(hand.name, "Rae Lin");
    assert_eq!(hand.position, "custom-developer");
    assert_eq!(hand.title, "Developer");
    assert_eq!(hand.dept, "Engineering");
    assert_eq!(hand.tone, "blue");
    assert_eq!(hand.duties, role.duties);
    let expected_tools: Vec<String> = ALL_TOOLS
        .iter()
        .filter(|t| !positions::is_record_tool(t))
        .map(|t| t.to_string())
        .collect();
    assert_eq!(hand.tools, expected_tools);
    assert!(!hand.signoff.is_empty());

    // The six built-in positions stay as quick picks.
    let positions = position_views();
    assert_eq!(positions.len(), 6);
    assert!(positions.iter().all(|p| !p.id.starts_with("custom-")));

    // The custom role shows on the board owner and in the hand's prompt.
    let state = add_job(&dir, "Ship the release build", "", hand.id).unwrap();
    let job = &state.jobs[0];
    assert_eq!(job.owner_name, "Rae Lin");
    assert_eq!(job.owner_title, "Developer");
    assert_eq!(job.owner_tone, "blue");
    let prompt = system_prompt(&dir, &hand, "general", &state.hands, false);
    assert!(prompt.contains("Build the desktop app."));
    assert!(prompt.contains("You are Rae Lin, the Developer at Acme Studio, a bot called a hand"));

    // Everything survives a reopen.
    let reopened = load_state(&dir).unwrap();
    let again = &reopened.hands[0];
    assert_eq!(again.title, "Developer");
    assert_eq!(again.dept, "Engineering");
    assert_eq!(again.duties, role.duties);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn custom_role_is_created_through_open_candidate_and_propose_hire() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();

    // open_candidate with a full custom role.
    let opened = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "open_candidate",
            &serde_json::json!({
                "position": "qa",
                "reason": "Releases keep breaking.",
                "title": "QA Engineer",
                "dept": "Product",
                "duties": ["Write test plans.", "Check releases before they ship."],
                "tone": "green",
                "tools": ["add_job", "move_job", "list_board", "ask_candidate"]
            }),
        )
        .unwrap()
    };
    assert!(opened.contains("Candidate #1"), "unexpected: {opened}");
    assert!(opened.contains("QA Engineer"), "unexpected: {opened}");
    let candidate = {
        let conn = open_db(&dir).unwrap();
        hire::get_candidate_conn(&conn, 1).unwrap().unwrap()
    };
    assert_eq!(candidate.position, "custom-qa-engineer");
    assert_eq!(candidate.title, "QA Engineer");
    assert_eq!(candidate.dept, "Product");
    assert_eq!(candidate.tone, "green");
    assert_eq!(candidate.duties, vec!["Write test plans.", "Check releases before they ship."]);

    // The candidate interview uses the custom duties from the role.
    let (url, bodies) = spawn_mock(vec![text_reply("I write a test plan first, then check every release step.")]).await;
    point_at(&dir, url);
    let settings = {
        let conn = open_db(&dir).unwrap();
        load_settings(&conn).unwrap()
    };
    let answer = hire::ask_candidate_flow(&dir, &mara, 1, "How do you protect a release?", &settings, CancellationToken::new())
        .await
        .unwrap();
    assert!(answer.contains("test plan"), "unexpected answer: {answer}");
    let seen = bodies.lock().unwrap();
    assert!(
        seen[0].contains("QA Engineer") && seen[0].contains("Write test plans."),
        "the interview prompt must use the custom role and its duties"
    );
    drop(seen);

    // propose_hire on that candidate, Chief of Staff proposes -> card.
    let proposed = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "propose_hire",
            &serde_json::json!({"candidate": 1, "name": "Tam Rivera", "why": "Keeps releases steady."}),
        )
        .unwrap()
    };
    assert!(proposed.contains("waiting on the owner's card"), "unexpected: {proposed}");
    let state = load_state(&dir).unwrap();
    let card = state.approvals[0].clone();
    let draft = card.hire.clone().unwrap();
    assert_eq!(draft.title, "QA Engineer");
    assert_eq!(draft.dept, "Product");
    assert_eq!(draft.tone, "green");
    assert_eq!(draft.duties, vec!["Write test plans.", "Check releases before they ship."]);
    assert_eq!(draft.tools, ALL_TOOLS.iter().map(|t| t.to_string()).collect::<Vec<_>>());
    assert!(card.content.contains("Duties:") && card.content.contains("Write test plans."));

    // Approving the card creates the hand with the custom role, not a built-in.
    let state = decide_approval(&dir, card.id, Decision::Approve, None, "Owner").unwrap();
    let tam = state.hands.iter().find(|h| h.name == "Tam Rivera").expect("custom hand exists");
    assert_eq!(tam.position, "custom-qa-engineer");
    assert_eq!(tam.title, "QA Engineer");
    assert_eq!(tam.dept, "Product");
    assert_eq!(tam.tone, "green");
    assert_eq!(tam.duties, vec!["Write test plans.", "Check releases before they ship."]);
    let expected_tools: Vec<String> = ALL_TOOLS
        .iter()
        .filter(|t| !positions::is_record_tool(t))
        .map(|t| t.to_string())
        .collect();
    assert_eq!(tam.tools, expected_tools);

    // propose_hire can also set the custom role at proposal time.
    {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "open_candidate",
            &serde_json::json!({"position": "support", "reason": "The app needs a builder."}),
        )
        .unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "propose_hire",
            &serde_json::json!({
                "candidate": 2,
                "name": "Devon Cole",
                "why": "Can build the next release.",
                "title": "Developer",
                "dept": "Engineering",
                "duties": ["Build the app.", "Ship fixes."],
                "tone": "purple",
                "tools": ["add_job", "move_job", "list_board"]
            }),
        )
        .unwrap();
    }
    let state = load_state(&dir).unwrap();
    let second = state.approvals.iter().find(|a| a.status == "pending").expect("second card");
    let second_draft = second.hire.clone().unwrap();
    assert_eq!(second_draft.title, "Developer");
    assert_eq!(second_draft.dept, "Engineering");
    assert_eq!(second_draft.tone, "purple");
    let state = decide_approval(&dir, second.id, Decision::Approve, None, "Owner").unwrap();
    let devon = state.hands.iter().find(|h| h.name == "Devon Cole").expect("developer hand exists");
    assert_eq!(devon.title, "Developer");
    assert_eq!(devon.dept, "Engineering");
    assert_eq!(devon.tone, "purple");
    assert_eq!(devon.duties, vec!["Build the app.", "Ship fixes."]);
    let expected_tools: Vec<String> = ALL_TOOLS
        .iter()
        .filter(|t| !positions::is_record_tool(t))
        .map(|t| t.to_string())
        .collect();
    assert_eq!(devon.tools, expected_tools);
    let _ = std::fs::remove_dir_all(&dir);
}

/* -------------------------------------------------- 5. update check */

async fn spawn_json(responses: Vec<serde_json::Value>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for value in responses {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let _ = read_full_request(&mut socket).await;
            let body = value.to_string();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = socket.write_all(head.as_bytes()).await;
            let _ = socket.write_all(body.as_bytes()).await;
            let _ = socket.flush().await;
            let _ = socket.shutdown().await;
        }
    });
    format!("http://{addr}/releases/latest")
}

#[tokio::test]
async fn update_check_reads_latest_release_notes_and_finds_the_setup_asset() {
    let release = serde_json::json!({
        "tag_name": "v9.9.9",
        "html_url": "https://github.com/Nom-nom-hub/roster/releases/tag/v9.9.9",
        "body": "## What changed\n- Chat is faster\n- Updates install in place",
        "assets": [
            {
                "name": "Roster_9.9.9_arm64-setup.exe",
                "browser_download_url": "https://github.com/Nom-nom-hub/roster/releases/download/v9.9.9/Roster_9.9.9_arm64-setup.exe"
            },
            {
                "name": "Roster_9.9.9_x64-setup.exe",
                "browser_download_url": "https://github.com/Nom-nom-hub/roster/releases/download/v9.9.9/Roster_9.9.9_x64-setup.exe"
            },
            {
                "name": "Roster-portable.exe",
                "browser_download_url": "https://github.com/Nom-nom-hub/roster/releases/download/v9.9.9/Roster-portable.exe"
            }
        ]
    });
    let current = serde_json::json!({
        "tag_name": "v0.0.4",
        "html_url": "https://github.com/Nom-nom-hub/roster/releases/tag/v0.0.4",
        "body": "notes for 0.0.4",
        "assets": []
    });
    let url = spawn_json(vec![release, current]).await;

    let info = roster_core::update::check_update_from_url("0.0.4", &url).await;
    assert_eq!(info.status, "available");
    assert_eq!(info.latest_version.as_deref(), Some("9.9.9"));
    assert!(
        info.notes.as_deref().unwrap_or("").contains("Chat is faster"),
        "release notes come from the GitHub release body"
    );
    assert_eq!(
        info.setup_url.as_deref(),
        Some("https://github.com/Nom-nom-hub/roster/releases/download/v9.9.9/Roster_9.9.9_x64-setup.exe"),
        "the setup exe asset is found and x64 is preferred"
    );
    assert_eq!(info.setup_name.as_deref(), Some("Roster_9.9.9_x64-setup.exe"));
    assert_eq!(
        info.portable_url.as_deref(),
        Some("https://github.com/Nom-nom-hub/roster/releases/download/v9.9.9/Roster-portable.exe")
    );

    let same = roster_core::update::check_update_from_url("0.0.4", &url).await;
    assert_eq!(same.status, "current", "the same version is not offered as an update");
    assert!(same.setup_url.is_none());
}
