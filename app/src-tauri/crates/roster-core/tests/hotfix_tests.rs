use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use roster_core::chat::system_prompt;
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_company() -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-hotfix-test-{}-{}-{}",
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
/// Every request body is kept so tests can check what the app sent to the model.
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

/* ------------------------------------------------------------------ prompt */

#[test]
fn system_prompt_states_bot_in_roster_identity_tools_and_act_first_rules() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let prompt = system_prompt(&dir, &mara, "general", &state.hands, false);

    // Identity: a bot called a hand, inside the Roster desktop app.
    assert!(prompt.contains("bot called a hand"), "missing bot-in-Roster identity");
    assert!(prompt.contains("Roster desktop app"));
    assert!(prompt.contains("You report to the owner."));
    assert!(prompt.contains("You live in this app"));
    // No invented services or channels.
    assert!(prompt.contains("You have your own machine with a browser for pages the owner allows; you have no email, no phone and no ability to recruit humans."));
    assert!(prompt.contains("Your machine: you work on your own machine, folder"));
    assert!(prompt.contains("You can open pages, read and write files and run commands there."));
    assert!(prompt.contains("Answer about your own abilities from your live tool list"));
    assert!(prompt.contains("Never invent a service, recipient, number or website."));
    assert!(prompt.contains("A bot is a bot here, never a human hire."));
    // Real tools, including the hiring and new read/edit tools.
    for tool in ["add_job", "move_job", "list_board", "request_approval", "propose_rule", "report_incident", "open_candidate", "ask_candidate", "propose_hire", "edit_job", "remove_job", "clear_done", "list_hands", "get_settings", "list_incidents", "list_approvals", "retract_approval", "amend_incident", "read_rules", "list_channel", "search_board", "add_comment"] {
        assert!(prompt.contains(tool), "prompt must list the live tool {tool}");
    }
    // How to act, without repeated walls of rules.
    assert!(prompt.contains("A job on the board is the green light"));
    assert!(prompt.contains("open -> doing -> done"));
    assert!(prompt.contains("Read the board or your role records only when the owner's message is about them"));
    assert!(prompt.contains("Never add a job that already exists"));
    assert!(prompt.contains("Never claim an email, message, post or payment was sent or went out"));
    assert!(prompt.contains("Custom roles are allowed"));
    assert!(prompt.contains("quick picks, not a limit"));
    assert!(prompt.contains("Do not repeat these"));
    assert!(prompt.contains("sales") && prompt.contains("support") && prompt.contains("ops"));
    assert!(prompt.contains("You report to the owner."));
    assert!(!prompt.contains("on your record"));
    let _ = std::fs::remove_dir_all(&dir);
}

/* -------------------------------------------------------------- hire flow */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hire_flow_opens_interviews_proposes_and_approve_or_discard_or_edit() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();

    // Interview answers come from the model (mock endpoint here).
    let (url, _bodies) = spawn_mock(vec![text_reply(
        "I would keep the pipeline honest, write quotes from the real price list and flag quiet deals.",
    )])
    .await;
    point_at(&dir, url);
    let settings = {
        let conn = open_db(&dir).unwrap();
        load_settings(&conn).unwrap()
    };

    // 1. open_candidate: a candidate bot, not on the roster yet.
    let opened = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "open_candidate",
            &serde_json::json!({"position": "sales", "reason": "Quotes are piling up"}),
        )
        .unwrap()
    };
    assert!(opened.contains("Candidate #1"), "unexpected: {opened}");
    assert!(opened.contains("not hired yet"));
    let candidates = {
        let conn = open_db(&dir).unwrap();
        hire::list_candidates_conn(&conn).unwrap()
    };
    assert_eq!(candidates.len(), 1);
    assert_eq!(candidates[0].position, "sales");
    assert_eq!(candidates[0].title, "Sales");
    assert!(!candidates[0].profile.is_empty());
    assert!(load_state(&dir).unwrap().hands.len() == 1, "a candidate is not a hand");

    // A role outside the six real positions becomes a custom role.
    let opened_custom = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "open_candidate",
            &serde_json::json!({"position": "developer", "reason": "Build a product"}),
        )
        .unwrap()
    };
    assert!(opened_custom.contains("Candidate #2"), "unexpected: {opened_custom}");
    assert!(opened_custom.contains("Developer"), "custom role title is set: {opened_custom}");

    // 2. ask_candidate: the candidate answers through the model, exchange stored.
    let answer = hire::ask_candidate_flow(&dir, &mara, 1, "How do you handle a quiet deal?", &settings, CancellationToken::new())
        .await
        .unwrap();
    assert!(answer.contains("pipeline"), "unexpected answer: {answer}");
    let candidate = {
        let conn = open_db(&dir).unwrap();
        hire::get_candidate_conn(&conn, 1).unwrap().unwrap()
    };
    assert_eq!(candidate.interview.len(), 1);
    assert_eq!(candidate.interview[0].question, "How do you handle a quiet deal?");

    // 3. propose_hire: one pending hire card, still no new hand.
    let proposed = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "propose_hire",
            &serde_json::json!({"candidate": 1, "name": "Nova Reed", "why": "Knows the price list and writes clear quotes."}),
        )
        .unwrap()
    };
    assert!(proposed.contains("waiting on the owner's card"), "unexpected: {proposed}");
    let state = load_state(&dir).unwrap();
    assert_eq!(state.hands.len(), 1);
    assert_eq!(state.approvals.len(), 1);
    let card = state.approvals[0].clone();
    assert_eq!(card.kind, "hire");
    assert_eq!(card.status, "pending");
    assert_eq!(card.title, "Hire Nova Reed as Sales");
    let draft = card.hire.clone().expect("hire card carries its details");
    assert_eq!(draft.name, "Nova Reed");
    assert_eq!(draft.title, "Sales");
    assert_eq!(draft.interview.len(), 1);
    assert!(card.content.contains("Interview:"));
    // A second card for the same candidate is refused.
    let dup = {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "propose_hire",
            &serde_json::json!({"candidate": 1, "name": "Nova Reed", "why": "Again."}),
        )
        .unwrap_err()
    };
    assert!(dup.contains("already has a hire card"), "unexpected: {dup}");

    // 4. Discard adds nobody.
    let state = decide_approval(&dir, card.id, Decision::Discard, None, "Owner").unwrap();
    assert_eq!(state.approvals[0].status, "discarded");
    assert_eq!(state.hands.len(), 1, "discarding a hire adds nobody");

    // 5. A second candidate: Edit changes name and role, then Approve creates the hand.
    {
        let conn = open_db(&dir).unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "open_candidate",
            &serde_json::json!({"position": "finance", "reason": "Invoices need chasing"}),
        )
        .unwrap();
        tools::dispatch_tool(
            &conn,
            &mara,
            "propose_hire",
            &serde_json::json!({"candidate": 3, "name": "Theo Park", "why": "Careful with numbers."}),
        )
        .unwrap();
    }
    let state = load_state(&dir).unwrap();
    let second = state.approvals.iter().find(|a| a.status == "pending").unwrap().clone();
    // The generic text edit is refused for a hire card.
    assert!(decide_approval(&dir, second.id, Decision::Edit, Some("new text"), "Owner").is_err());
    let state = db::edit_hire_approval(&dir, second.id, Some("Theo Park Jr"), Some("support"), "Owner").unwrap();
    let edited = state.approvals.iter().find(|a| a.id == second.id).unwrap();
    assert_eq!(edited.status, "pending");
    assert_eq!(edited.title, "Hire Theo Park Jr as Support");
    let edited_draft = edited.hire.clone().unwrap();
    assert_eq!(edited_draft.name, "Theo Park Jr");
    assert_eq!(edited_draft.position, "support");
    assert_eq!(edited_draft.title, "Support");

    let state = decide_approval(&dir, second.id, Decision::Approve, None, "Owner").unwrap();
    assert_eq!(state.hands.len(), 2, "approving a hire creates the hand for real");
    let hired = state.hands.iter().find(|h| h.name == "Theo Park Jr").expect("new hand exists");
    assert_eq!(hired.position, "support");
    assert_eq!(hired.title, "Support");
    assert_eq!(hired.model, "", "uses the company default model");
    assert!(hired.tools.contains(&"open_candidate".to_string()));
    assert!(hired.tools.contains(&"ask_candidate".to_string()));
    assert!(hired.tools.contains(&"propose_hire".to_string()));
    assert!(hired.tools.contains(&"move_job".to_string()));
    assert!(!hired.signoff.is_empty());
    // The approved hand joins # general straight away.
    let welcome = state
        .messages
        .iter()
        .find(|m| m.channel == "general" && m.hand_id == Some(hired.id))
        .expect("welcome message in # general");
    assert_eq!(welcome.author, "Theo Park Jr");
    assert!(welcome.content.contains("Theo Park Jr"));
    // The new hand can be @mentioned and gets its own channel right away.
    let picked = pick_responders(&state.hands, "general", "@theo what is first?");
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].id, hired.id);
    let own = pick_responders(&state.hands, &format!("hand-{}", hired.id), "hi");
    assert_eq!(own[0].id, hired.id);
    // The sign-off log records the edit and the approval.
    assert!(state.log.iter().any(|l| l.action == "edited" && l.detail.contains("Theo Park Jr")));
    assert!(state.log.iter().any(|l| l.action == "approved" && l.detail.contains("Theo Park Jr")));

    // Everything survives a reopen.
    let reopened = load_state(&dir).unwrap();
    assert_eq!(reopened.hands.len(), 2);
    assert_eq!(reopened.approvals.iter().find(|a| a.id == second.id).unwrap().hire.as_ref().unwrap().position, "support");
    let _ = std::fs::remove_dir_all(&dir);
}

/* -------------------------------------------------------------- board loop */

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn hand_works_own_board_job_in_one_turn_and_gets_nudged_if_it_stalls() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara_id = state.hands[0].id;
    add_job(&dir, "Write the launch checklist", "Make the checklist for launch week.", mara_id).unwrap();

    // Round 1: the hand stalls with a question and no tool call.
    // Round 2 (after the nudge): it moves the job and writes the deliverable.
    // Round 3: it reports what moved.
    let (url, bodies) = spawn_mock(vec![
        text_reply("Which jobs should I start with, and what budget should I use?"),
        tool_reply(
            "move_job",
            &serde_json::json!({
                "job": 1,
                "status": "doing",
                "detail": "Launch checklist: 1) Freeze copy. 2) Check the price list. 3) Send the announcement for approval. 4) Test the download link."
            }),
        ),
        text_reply("Moved #1 Write the launch checklist to doing and wrote the checklist in the job. Check the four steps before launch."),
    ])
    .await;
    point_at(&dir, url);

    let (events, sink) = collect_events();
    send_message(
        dir.clone(),
        "general".to_string(),
        "work your board".to_string(),
        "req-board".to_string(),
        sink,
        CancellationToken::new(),
    )
    .await;

    let state = load_state(&dir).unwrap();
    let job = state.jobs.iter().find(|j| j.id == 1).unwrap();
    assert_eq!(job.status, "doing", "the hand must move the job it owns");
    assert!(job.detail.contains("Launch checklist"), "the real deliverable is saved in the job");
    assert!(job.detail.contains("Freeze copy"));
    let hand_message = state.messages.iter().find(|m| m.role == "hand").expect("hand report saved");
    assert!(hand_message.content.contains("Moved #1"));
    assert!(!hand_message.content.contains("Which jobs should I start with"), "the stalled text is replaced by the real report");
    assert!(events.lock().unwrap().iter().any(|e| matches!(e, ChatEvent::Tool { summary, .. } if summary.contains("Moved"))));

    // The app nudged the hand once with a short system line, then let it continue.
    let seen = bodies.lock().unwrap();
    assert_eq!(seen.len(), 3, "stall round, nudge round and final round");
    assert!(seen[1].contains("The owner already approved. Work the jobs now with your tools"), "the nudge is sent to the model");
    assert!(seen[0].contains("Board work now"), "the prompt says the board is the green light");
    let _ = std::fs::remove_dir_all(&dir);
}

/* ---------------------------------------------------------------- helpers */

fn collect_events() -> (Arc<Mutex<Vec<ChatEvent>>>, EventSink) {
    let store = Arc::new(Mutex::new(Vec::new()));
    let clone = store.clone();
    let sink: EventSink = Arc::new(move |event| {
        clone.lock().unwrap().push(event);
    });
    (store, sink)
}
