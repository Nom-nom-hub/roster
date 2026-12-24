use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use roster_core::chat::{addresses_group, system_prompt, MAX_HAND_REPLIES};
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_company() -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v003-test-{}-{}-{}",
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

/* ------------------------------------------------------------- mock server */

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

/// Tiny scripted HTTP server. Each accepted connection gets the next SSE body.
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
        "req-v003".to_string(),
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

/* ------------------------------------------------------------------ prompt */

#[test]
fn prompt_forbids_salary_and_human_recruiting_words_and_teaches_team_talk() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let prompt = system_prompt(&dir, &mara, "general", &state.hands, false);

    assert!(prompt.contains("bot called a hand"));
    assert!(prompt.contains("Roster desktop app"));
    // Money talk is killed: no salary, FTE or human recruiting words.
    assert!(
        prompt.contains("You never ask about salaries, day rates, human recruiting costs or agency fees"),
        "prompt must forbid asking about salaries"
    );
    assert!(
        prompt.contains("The only real cost is model use, and it is capped in Settings"),
        "prompt must name model use as the only real cost"
    );
    assert!(
        prompt.contains("Never write the words salary, FTE, Indeed, LinkedIn, recruiter or job posting in a message"),
        "prompt must name the banned recruiting words"
    );
    assert!(prompt.contains("Never talk about human recruiting"));
    // Team talk in # general.
    assert!(prompt.contains("You can talk to your teammates"));
    assert!(prompt.contains("Name them with @Name when you want them to answer or own something"));
    assert!(prompt.contains("Answer when you are named"));
    assert!(prompt.contains("Keep it to one or two sentences in team talk"));
    // Hiring through the team and the chief.
    assert!(prompt.contains("endorse_hire"));
    assert!(prompt.contains("Chief of Staff agreed"));
    assert!(prompt.contains("Only the Chief of Staff endorses or turns it down"));
    assert!(prompt.contains("If Teck names a bot he wants"));
    assert!(prompt.contains("Never refuse Teck's pick"));
    assert!(prompt.contains("i want it anyway"));
    assert!(prompt.contains("The team talks about the hire in # general first"));
    assert!(prompt.contains("If there is no Chief of Staff in the company, any hand may bring the card to Teck directly"));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn group_phrases_are_recognised() {
    for phrase in ["everyone here?", "you two talk", "introduce yourselves", "team?", "Team?"] {
        assert!(addresses_group(phrase), "should be a group address: {phrase}");
    }
    for phrase in ["@mara you there", "work your board", "hello"] {
        assert!(!addresses_group(phrase), "should not be a group address: {phrase}");
    }
}

/* -------------------------------------------------------------- team talk */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hand_naming_another_hand_starts_its_turn_with_history() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let _nova = hire_hand(&dir, "Nova Reed", "sales", "").unwrap();
    assert_eq!(state.hands.len(), 1);

    let (url, bodies) = spawn_mock(vec![
        text_reply("I will pass the Northwind quote to @Nova. She owns it."),
        text_reply("Got it, I will draft the quote for Northwind today."),
    ])
    .await;
    point_at(&dir, url);
    send(&dir, "Mara, take the Northwind quote").await;

    let messages = hand_messages(&dir);
    assert_eq!(messages.len(), 2, "Mara answers, then Nova answers on her own");
    assert_eq!(messages[0].author, "Mara Chen");
    assert_eq!(messages[1].author, "Nova Reed");
    assert!(messages[1].content.contains("draft the quote"));
    let seen = bodies.lock().unwrap();
    assert_eq!(seen.len(), 2, "two model turns: Mara then Nova");
    // The second hand sees the full channel history, including the first hand's message.
    assert!(
        seen[1].contains("Mara Chen (Chief of Staff): I will pass the Northwind quote to @Nova"),
        "Nova must see Mara's message in her history"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn group_message_makes_every_hand_answer_in_turn() {
    let dir = new_company();
    hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    hire_hand(&dir, "Nova Reed", "sales", "").unwrap();

    let (url, bodies) = spawn_mock(vec![
        text_reply("Here, keeping the board moving."),
        text_reply("Here and ready for quotes."),
    ])
    .await;
    point_at(&dir, url);
    assert_eq!(pick_responders(&load_state(&dir).unwrap().hands, "general", "everyone here?").len(), 2);
    send(&dir, "everyone here?").await;

    let messages = hand_messages(&dir);
    assert_eq!(messages.len(), 2, "both hands answer a group message");
    assert_eq!(messages[0].author, "Mara Chen", "the Chief of Staff goes first");
    assert_eq!(messages[1].author, "Nova Reed");
    assert!(messages[0].content.contains("Here"));
    assert!(messages[1].content.contains("Here"));
    assert_eq!(bodies.lock().unwrap().len(), 2);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn four_reply_cap_stops_a_ping_pong_loop() {
    let dir = new_company();
    hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    hire_hand(&dir, "Nova Reed", "sales", "").unwrap();

    let (url, bodies) = spawn_mock(vec![
        text_reply("@Nova take the first step."),
        text_reply("@Mara I took it, your turn."),
        text_reply("@Nova now you."),
        text_reply("@Mara now you."),
        text_reply("@Nova this fifth reply must never be asked for."),
    ])
    .await;
    point_at(&dir, url);
    send(&dir, "Mara, start the chain").await;

    let messages = hand_messages(&dir);
    assert_eq!(messages.len(), MAX_HAND_REPLIES, "exactly four hand replies");
    assert_eq!(messages.last().unwrap().author, "Nova Reed");
    assert_eq!(bodies.lock().unwrap().len(), MAX_HAND_REPLIES, "no fifth model call");
    assert!(!messages.iter().any(|m| m.content.contains("fifth reply")));
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------------------- hiring via chief */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chief_endorsed_hire_goes_through_team_talk_and_decline_makes_no_card() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let state = hire_hand(&dir, "Nova Reed", "sales", "").unwrap();
    let nova = state.hands.iter().find(|h| h.name == "Nova Reed").unwrap().clone();

    // Nova opens a candidate and proposes a hire. With a Chief of Staff on the
    // team this must NOT create an approval card yet.
    let opened = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &nova,
            "open_candidate",
            &serde_json::json!({"position": "support", "reason": "Customer messages pile up while I chase quotes."}),
        )
        .unwrap()
    };
    assert!(opened.contains("Candidate #1"), "unexpected: {opened}");
    let proposed = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &nova,
            "propose_hire",
            &serde_json::json!({"candidate": 1, "name": "Theo Park", "why": "Keeps customer replies calm and on time."}),
        )
        .unwrap()
    };
    assert!(proposed.contains("recorded for the Chief of Staff"), "unexpected: {proposed}");
    assert!(proposed.contains("No card exists yet"));
    let state = load_state(&dir).unwrap();
    assert!(state.approvals.is_empty(), "a non-chief proposal is not a card yet");
    let candidate = {
        let conn = open_db(&dir).unwrap();
        hire::get_candidate_conn(&conn, 1).unwrap().unwrap()
    };
    assert_eq!(candidate.stage, "awaiting_chief");
    assert_eq!(candidate.proposed_by, "Nova Reed");

    // A non-chief cannot endorse it.
    let refused = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &nova,
            "endorse_hire",
            &serde_json::json!({"candidate": 1, "decision": "endorse", "why": "I like it."}),
        )
        .unwrap_err()
    };
    assert!(refused.contains("Only the Chief of Staff"), "unexpected: {refused}");

    // Team talk in # general: Nova says why, then Teck asks the Chief of Staff.
    {
        let conn = open_db(&dir).unwrap();
        insert_message(
            &conn,
            "general",
            "hand",
            "Nova Reed",
            Some(nova.id),
            "I opened a Support candidate because customer messages pile up while I chase quotes. @Mara Chen can you review?",
        )
        .unwrap();
    }
    let prompt = system_prompt(&dir, &mara, "general", &state.hands, false);
    assert!(prompt.contains("Hire proposals waiting for the Chief of Staff"));
    assert!(prompt.contains("candidate #1"));
    assert!(prompt.contains("Theo Park"));

    // The Chief of Staff endorses through a real chat turn with the tool.
    let (url, bodies) = spawn_mock(vec![
        tool_reply(
            "endorse_hire",
            &serde_json::json!({"candidate": 1, "decision": "endorse", "name": "Theo Park", "why": "Takes the customer thread off Nova's plate."}),
        ),
        text_reply("I endorse Theo Park for Support. The card is with Teck."),
    ])
    .await;
    point_at(&dir, url);
    send(&dir, "Thoughts on the support hire, @Mara Chen?").await;
    assert_eq!(bodies.lock().unwrap().len(), 2, "tool round then the chief's reply");

    let state = load_state(&dir).unwrap();
    assert_eq!(state.approvals.len(), 1, "the endorsed hire creates one card");
    let card = state.approvals[0].clone();
    assert_eq!(card.kind, "hire");
    assert_eq!(card.status, "pending");
    assert_eq!(card.title, "Hire Theo Park as Support");
    let draft = card.hire.clone().expect("hire card carries its details");
    assert!(draft.chief_agreed, "the card records the Chief of Staff endorsement");
    assert!(card.content.contains("Chief of Staff agreed"));
    assert!(card.content.contains("Takes the customer thread off Nova's plate."));
    let candidate = {
        let conn = open_db(&dir).unwrap();
        hire::get_candidate_conn(&conn, 1).unwrap().unwrap()
    };
    assert_eq!(candidate.stage, "endorsed");

    // Teck approves the card: the hand joins the roster.
    let state = decide_approval(&dir, card.id, Decision::Approve, None, "Teck").unwrap();
    assert_eq!(state.hands.len(), 3, "approving the card adds the hand");
    assert!(state.hands.iter().any(|h| h.name == "Theo Park" && h.position == "support"));
    assert!(state.messages.iter().any(|m| m.channel == "general" && m.author == "Theo Park"));

    // A second proposal the Chief of Staff turns down makes no card.
    {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &nova,
            "open_candidate",
            &serde_json::json!({"position": "finance", "reason": "Invoices need chasing."}),
        )
        .unwrap();
        tools::dispatch_tool(
            &conn,
            &nova,
            "propose_hire",
            &serde_json::json!({"candidate": 2, "name": "Rae Lin", "why": "Careful with numbers."}),
        )
        .unwrap();
    }
    let before = load_state(&dir).unwrap().approvals.len();
    let declined = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "endorse_hire",
            &serde_json::json!({"candidate": 2, "decision": "decline", "why": "Finance work is light this month."}),
        )
        .unwrap()
    };
    assert!(declined.contains("Turned down candidate #2"), "unexpected: {declined}");
    assert!(declined.contains("No card goes to Teck"));
    let state = load_state(&dir).unwrap();
    assert_eq!(state.approvals.len(), before, "a turned-down hire makes no card");
    assert_eq!(state.hands.len(), 3, "a turned-down hire adds nobody");
    let second = {
        let conn = open_db(&dir).unwrap();
        hire::get_candidate_conn(&conn, 2).unwrap().unwrap()
    };
    assert_eq!(second.stage, "declined");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn hire_without_a_chief_goes_straight_to_teck() {
    let dir = new_company();
    let state = hire_hand(&dir, "Nova Reed", "sales", "").unwrap();
    let nova = state.hands[0].clone();
    let result = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &nova,
            "open_candidate",
            &serde_json::json!({"position": "support", "reason": "Customer messages pile up."}),
        )
        .unwrap();
        tools::dispatch_tool(
            &conn,
            &nova,
            "propose_hire",
            &serde_json::json!({"candidate": 1, "name": "Theo Park", "why": "Keeps replies calm."}),
        )
        .unwrap()
    };
    assert!(result.contains("waiting on Teck's card"), "unexpected: {result}");
    let state = load_state(&dir).unwrap();
    assert_eq!(state.approvals.len(), 1);
    let draft = state.approvals[0].hire.clone().unwrap();
    assert!(!draft.chief_agreed, "no Chief of Staff, so no chief endorsement on the card");
    assert!(!state.approvals[0].content.contains("Chief of Staff agreed"));
    let _ = std::fs::remove_dir_all(&dir);
}
