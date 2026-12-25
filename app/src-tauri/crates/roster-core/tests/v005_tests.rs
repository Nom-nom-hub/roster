use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use roster_core::chat::{sanitize_hand_reply, system_prompt};
use roster_core::*;
use rusqlite::{params, Connection};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v005-{label}-{}-{}-{}",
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

fn new_company_owner(owner: &str) -> std::path::PathBuf {
    let dir = temp_dir("company");
    create_company_with_owner(
        &dir,
        "Acme Studio",
        "We design brands for small shops.",
        "Invoices and follow-ups",
        owner,
    )
    .unwrap();
    dir
}

fn new_company() -> std::path::PathBuf {
    new_company_owner("")
}

/* ------------------------------------------------------- mock HTTP server */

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

/* -------------------------------------------------------- 1. old database */

#[test]
fn company_database_in_0001_shape_gets_live_tools_and_open_candidate_works() {
    let dir = temp_dir("old-db");
    std::fs::create_dir_all(&dir).unwrap();
    let db = dir.join("roster.db");
    {
        let conn = Connection::open(&db).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);
            CREATE TABLE hands (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                name TEXT NOT NULL,
                position TEXT NOT NULL,
                title TEXT NOT NULL,
                tone TEXT NOT NULL,
                variant INTEGER NOT NULL,
                duties TEXT NOT NULL,
                tools TEXT NOT NULL,
                signoff TEXT NOT NULL,
                model TEXT NOT NULL DEFAULT '',
                hired_at INTEGER NOT NULL
            );
            CREATE TABLE messages (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                channel TEXT NOT NULL,
                role TEXT NOT NULL,
                author TEXT NOT NULL,
                hand_id INTEGER,
                content TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE jobs (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                title TEXT NOT NULL,
                detail TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL CHECK (status IN ('backlog', 'open', 'doing', 'done')),
                owner_id INTEGER NOT NULL REFERENCES hands(id),
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );
            CREATE TABLE approvals (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                hand_id INTEGER,
                hand_name TEXT NOT NULL,
                kind TEXT NOT NULL,
                title TEXT NOT NULL,
                recipient TEXT,
                content TEXT NOT NULL,
                status TEXT NOT NULL CHECK (status IN ('pending', 'approved', 'discarded')),
                created_at INTEGER NOT NULL,
                decided_at INTEGER,
                decided_by TEXT
            );
            CREATE TABLE approval_log (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                at INTEGER NOT NULL,
                actor TEXT NOT NULL,
                action TEXT NOT NULL,
                approval_id INTEGER,
                detail TEXT NOT NULL
            );
            CREATE TABLE rules (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                text TEXT NOT NULL,
                source TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );
            CREATE TABLE incidents (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                rule_id INTEGER,
                rule_text TEXT NOT NULL,
                hand_name TEXT NOT NULL,
                detail TEXT NOT NULL,
                at INTEGER NOT NULL
            );
            CREATE TABLE settings (
                id INTEGER PRIMARY KEY CHECK (id = 1),
                base_url TEXT NOT NULL,
                model TEXT NOT NULL,
                api_key TEXT NOT NULL,
                spend_cap_usd REAL NOT NULL,
                spent_usd REAL NOT NULL,
                price_in_per_mtok REAL NOT NULL,
                price_out_per_mtok REAL NOT NULL
            );
            "#,
        )
        .unwrap();
        for (k, v) in [
            ("name", "Old Company"),
            ("does", "Old work"),
            ("off_plate", "Old chores"),
            ("created_at", "1700000000000"),
        ] {
            conn.execute("INSERT INTO meta(key, value) VALUES (?1, ?2)", params![k, v]).unwrap();
        }
        let old_tools = serde_json::to_string(&vec![
            "add_job", "move_job", "assign_job", "request_approval", "propose_rule", "report_incident",
        ])
        .unwrap();
        conn.execute(
            "INSERT INTO hands(name, position, title, tone, variant, duties, tools, signoff, model, hired_at)
             VALUES ('Jan', 'sales', 'Sales', 'orange', 2, '[\"Sell things.\"]', ?1, '[\"Anything that leaves needs Teck''s approval.\"]', '', 1700000000000)",
            params![old_tools],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO jobs(title, detail, status, owner_id, created_at, updated_at)
             VALUES ('Old job', 'A detail with stray quote-bracket \">at the end', 'open', 1, 1700000000000, 1700000000000)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO rules(text, source, created_at) VALUES ('Nothing leaves Roster without Teck''s approval.', 'Starter', 1700000000000)",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO settings(id, base_url, model, api_key, spend_cap_usd, spent_usd, price_in_per_mtok, price_out_per_mtok)
             VALUES (1, 'http://localhost:11434/v1', 'local', '', 5.0, 0.0, 0.0, 0.0)",
            [],
        )
        .unwrap();
    }

    let state = load_state(&dir).expect("old database opens and migrates");
    let jan = state.hands[0].clone();
    assert_eq!(jan.name, "Jan");
    let expected_tools = effective_tools(&jan.position);
    assert_eq!(jan.tools, expected_tools, "every old hand gets the current live tool set for its position");
    for tool in &expected_tools {
        assert!(jan.tools.iter().any(|t| t == tool), "missing live tool {tool}");
    }
    assert_eq!(state.jobs[0].detail, "A detail with stray quote-bracket at the end");
    assert!(!state.rules[0].text.contains("Teck"), "old owner wording is neutralized");
    assert!(state.rules[0].text.contains("the owner's"));

    // The old hand can open a candidate today.
    let conn = open_db(&dir).unwrap();
    let opened = tools::dispatch_tool(
        &conn,
        &jan,
        "open_candidate",
        &serde_json::json!({"position": "developer", "reason": "The app needs a builder."}),
    )
    .expect("open_candidate must succeed for a hand hired on 0.0.1");
    assert!(opened.contains("Candidate #1"), "unexpected: {opened}");
    assert!(opened.contains("Developer"), "unexpected: {opened}");

    let prompt = system_prompt(&dir, &jan, "general", &state.hands, false);
    for tool in effective_tools(&jan.position) {
        assert!(prompt.contains(&tool), "prompt must list {tool}");
    }
    assert!(!prompt.contains("Tools enabled on your record"));
    assert!(!prompt.contains("on your record"));
    assert!(!prompt.contains("Teck"));
    let _ = std::fs::remove_dir_all(&dir);
}

/* ---------------------------------------------------------- 2. owner name */

#[test]
fn owner_name_appears_at_most_once_and_blank_uses_the_owner() {
    let dir = new_company_owner("Alex Rivera");
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let prompt = system_prompt(&dir, &mara, "general", &state.hands, false);
    assert_eq!(prompt.matches("Alex Rivera").count(), 1, "owner name must appear at most once");
    assert!(prompt.contains("The owner is Alex Rivera."));
    assert!(!prompt.contains("Teck"), "no hardcoded personal name");
    assert!(!prompt.contains("Teck's"));
    assert!(!prompt.contains("Founder"));
    // The owner name is stored with the company and can be changed in Settings.
    let state = set_owner_name(&dir, "Jordan Lee").unwrap();
    assert_eq!(state.company.owner_name, "Jordan Lee");
    let prompt = system_prompt(&dir, &mara, "general", &state.hands, false);
    assert_eq!(prompt.matches("Jordan Lee").count(), 1);
    assert!(!prompt.contains("Alex Rivera"));
    // Existing company keeps its name.
    assert_eq!(state.company.name, "Acme Studio");

    let empty = new_company();
    let state = hire_hand(&empty, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let prompt = system_prompt(&empty, &mara, "general", &state.hands, false);
    assert!(prompt.contains("the owner"));
    assert!(!prompt.contains("The owner is ."));
    assert!(!prompt.contains("Alex Rivera"));
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&empty);
}

/* --------------------------------------------------------- 3. prompt size */

#[test]
fn prompt_is_short_live_and_has_no_closed_jobs_or_repeated_rules() {
    let dir = new_company_owner("Alex Rivera");
    let state = hire_hand(&dir, "Jan", "sales", "").unwrap();
    let jan = state.hands[0].clone();
    for i in 1..=20 {
        add_job(&dir, &format!("Open job number {i}"), &format!("detail {i}"), jan.id).unwrap();
    }
    let state = add_job(&dir, "Closed secret job", "SECRET CLOSED DETAIL that must not appear", jan.id).unwrap();
    let closed_id = state.jobs.iter().find(|j| j.title == "Closed secret job").unwrap().id;
    move_job(&dir, closed_id, "done").unwrap();

    let prompt = system_prompt(&dir, &jan, "general", &state.hands, false);
    // The handbook look section ("How a real company looks") adds a short fixed
    // section to every prompt; the prompt still stays well under 7.6k chars.
    assert!(prompt.len() < 7600, "prompt is still too big: {} chars", prompt.len());
    assert!(!prompt.contains("SECRET CLOSED DETAIL"), "closed job details must not be in the prompt");
    assert!(!prompt.contains("Closed secret job"), "closed jobs must not be in the prompt");
    assert!(prompt.contains("Open job number 1"));
    assert!(!prompt.contains("Open job number 20"), "open jobs are capped at 15");
    assert!(prompt.contains("(+5 more; use list_board)"));
    for tool in effective_tools(&jan.position) {
        assert!(prompt.contains(&tool), "all live tools must be present: {tool}");
    }
    assert!(prompt.contains("Custom roles are allowed"));
    assert!(prompt.contains("quick picks, not a limit"));
    assert_eq!(prompt.matches("Alex Rivera").count(), 1);
    // Each section heading appears once.
    for heading in ["Company:", "Tools:", "How to act:", "Team:", "Hiring:", "Your duties:", "Your sign-off rules:", "Company handbook (rules you must follow):", "Do not repeat these:", "Open jobs on the board:"] {
        assert_eq!(prompt.matches(heading).count(), 1, "heading repeated or missing: {heading}");
    }
    // Rules are not repeated word for word in more than one section.
    let lines: Vec<&str> = prompt.lines().map(|l| l.trim()).filter(|l| l.len() > 40).collect();
    for (i, line) in lines.iter().enumerate() {
        for other in &lines[i + 1..] {
            assert_ne!(line, other, "duplicated prompt line");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/* ------------------------------------------------------- 4. decisions stay */

#[test]
fn decisions_and_delete_survive_reopening_the_database() {
    let dir = new_company();
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let a1 = request_approval_conn(
        &open_db(&dir).unwrap(),
        Some(mara.id),
        &mara.name,
        "message",
        "Reply to Northwind",
        Some("Northwind"),
        "We can deliver on Friday.",
    )
    .unwrap();
    let a2 = request_approval_conn(
        &open_db(&dir).unwrap(),
        Some(mara.id),
        &mara.name,
        "post",
        "Launch post",
        None,
        "We are live.",
    )
    .unwrap();
    let a3 = request_approval_conn(
        &open_db(&dir).unwrap(),
        Some(mara.id),
        &mara.name,
        "other",
        "Delete me",
        None,
        "Temporary card.",
    )
    .unwrap();

    // Approve one card, edit one (stays pending with new text), discard one.
    decide_approval(&dir, a1.id, Decision::Approve, None, "Alex Rivera").unwrap();
    decide_approval(&dir, a2.id, Decision::Edit, Some("Edited launch post."), "Alex Rivera").unwrap();
    decide_approval(&dir, a3.id, Decision::Discard, None, "Alex Rivera").unwrap();
    // Delete a decided card for good.
    delete_approval(&dir, a3.id, "Alex Rivera").unwrap();

    // "Restart": every call above opened and closed its own connection. Reopen fresh.
    let state = load_state(&dir).unwrap();
    let one = state.approvals.iter().find(|a| a.id == a1.id).expect("approved card stays");
    assert_eq!(one.status, "approved");
    assert_eq!(one.decided_by.as_deref(), Some("Alex Rivera"));
    let two = state.approvals.iter().find(|a| a.id == a2.id).expect("edited card stays");
    assert_eq!(two.content, "Edited launch post.");
    assert_eq!(two.status, "pending", "edit keeps the card waiting with the new text");
    assert!(!state.approvals.iter().any(|a| a.id == a3.id), "deleted card never returns");
    assert!(state.approvals.iter().filter(|a| a.status == "pending").count() == 1);
    let _ = std::fs::remove_dir_all(&dir);
}

/* --------------------------------------------------------- 5. new tools */

#[test]
fn new_tools_edit_search_comment_clear_archive_and_read_the_truth() {
    let dir = new_company_owner("Alex Rivera");
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo = state.hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    let job_a = add_job(&dir, "Chase the invoice", "", mara.id).unwrap().jobs[0].id;
    let job_b = add_job(&dir, "Pay the supplier", "", theo.id).unwrap().jobs[1].id;
    let conn = open_db(&dir).unwrap();

    // edit_job: title, detail, status, owner and due date.
    let out = tools::dispatch_tool(
        &conn,
        &mara,
        "edit_job",
        &serde_json::json!({
            "job": job_a,
            "title": "Chase the late invoice",
            "detail": "Call Northwind and record the answer.",
            "status": "doing",
            "owner": "Theo",
            "due_date": "2026-01-15"
        }),
    )
    .unwrap();
    assert!(out.contains("Chase the late invoice"), "unexpected: {out}");
    let job = get_job(&conn, job_a).unwrap().unwrap();
    assert_eq!(job.title, "Chase the late invoice");
    assert_eq!(job.detail, "Call Northwind and record the answer.");
    assert_eq!(job.status, "doing");
    assert_eq!(job.owner_name, "Theo Park");
    assert_eq!(job.due_date, "2026-01-15");
    assert!(tools::dispatch_tool(&conn, &mara, "edit_job", &serde_json::json!({"job": job_a, "due_date": "tomorrow"})).is_err());

    // add_comment and the comments thread.
    let out = tools::dispatch_tool(
        &conn,
        &theo,
        "add_comment",
        &serde_json::json!({"job": job_a, "content": "Northwind says the cheque is in the post."}),
    )
    .unwrap();
    assert!(out.contains("Comment #1"));
    let job = get_job(&conn, job_a).unwrap().unwrap();
    assert_eq!(job.comments.len(), 1);
    assert_eq!(job.comments[0].author, "Theo Park");
    assert_eq!(job.comments[0].content, "Northwind says the cheque is in the post.");

    // search_board filters by owner, status and text.
    let by_owner = tools::dispatch_tool(&conn, &mara, "search_board", &serde_json::json!({"owner": "Theo"})).unwrap();
    assert!(by_owner.contains("Chase the late invoice") && by_owner.contains("Pay the supplier"));
    let by_status = tools::dispatch_tool(&conn, &mara, "search_board", &serde_json::json!({"status": "doing"})).unwrap();
    assert!(by_status.contains("Chase the late invoice") && !by_status.contains("Pay the supplier"));
    let by_text = tools::dispatch_tool(&conn, &mara, "search_board", &serde_json::json!({"text": "supplier"})).unwrap();
    assert!(by_text.contains("Pay the supplier") && !by_text.contains("Chase the late invoice"));
    let none = tools::dispatch_tool(&conn, &mara, "search_board", &serde_json::json!({"text": "nothing matches"})).unwrap();
    assert!(none.contains("No jobs match"));

    // list_hands: roles, ownership and load.
    let hands = tools::dispatch_tool(&conn, &mara, "list_hands", &serde_json::json!({})).unwrap();
    assert!(hands.contains("Mara Chen") && hands.contains("Chief of Staff") && hands.contains("Theo Park") && hands.contains("Finance"));
    assert!(hands.contains("2 open jobs"), "load summary missing: {hands}");

    // get_settings: cap and spend, never the API key.
    let state = save_settings(
        &dir,
        &SettingsInput {
            base_url: "http://localhost:11434/v1".to_string(),
            model: "local".to_string(),
            api_key: "super-secret-key".to_string(),
            spend_cap_usd: 7.5,
            price_in_per_mtok: 0.0,
            price_out_per_mtok: 0.0,
        },
    )
    .unwrap();
    assert_eq!(state.company.owner_name, "Alex Rivera");
    let settings = tools::dispatch_tool(&conn, &mara, "get_settings", &serde_json::json!({})).unwrap();
    assert!(settings.contains("Spend cap: $7.50"));
    assert!(!settings.contains("super-secret-key"));

    // read_rules: handbook and accepted status.
    let rules = tools::dispatch_tool(&conn, &mara, "read_rules", &serde_json::json!({})).unwrap();
    assert!(rules.contains("Handbook rules (all accepted)"));
    assert!(rules.contains("Every job on the board has exactly one owner."));
    let proposed = tools::dispatch_tool(&conn, &mara, "propose_rule", &serde_json::json!({"text": "Call the supplier before paying."})).unwrap();
    assert!(proposed.contains("accepted"));
    let rules = tools::dispatch_tool(&conn, &mara, "read_rules", &serde_json::json!({})).unwrap();
    assert!(rules.contains("Call the supplier before paying."));

    // list_channel reads chat history.
    insert_message(&conn, "general", "user", "Alex Rivera", None, "Morning team.").unwrap();
    insert_message(&conn, "general", "hand", "Mara Chen", Some(mara.id), "Morning. Two jobs are moving.").unwrap();
    let chat = tools::dispatch_tool(&conn, &theo, "list_channel", &serde_json::json!({"channel": "general", "limit": 10})).unwrap();
    assert!(chat.contains("Morning team.") && chat.contains("Morning. Two jobs are moving."));
    assert!(tools::dispatch_tool(&conn, &theo, "list_channel", &serde_json::json!({"channel": "hand-999"})).is_err());

    // remove_job archives with a reason and leaves the board.
    let out = tools::dispatch_tool(&conn, &mara, "remove_job", &serde_json::json!({"job": job_b, "reason": "Supplier was paid another way."})).unwrap();
    assert!(out.contains("Archived job #"), "unexpected: {out}");
    assert!(get_job(&conn, job_b).unwrap().unwrap().archived);
    assert!(list_jobs(&conn).unwrap().iter().all(|j| j.id != job_b));
    assert!(tools::dispatch_tool(&conn, &mara, "remove_job", &serde_json::json!({"job": job_a, "reason": ""})).is_err());
    let found = tools::dispatch_tool(&conn, &mara, "search_board", &serde_json::json!({"text": "supplier"})).unwrap();
    assert!(found.contains("No jobs match"), "archived jobs stay out of search: {found}");

    // clear_done removes finished jobs only.
    tools::dispatch_tool(&conn, &conn_hand(&conn, "Theo Park"), "move_job", &serde_json::json!({"job": job_a, "status": "done"})).unwrap();
    let cleared = tools::dispatch_tool(&conn, &mara, "clear_done", &serde_json::json!({})).unwrap();
    assert!(cleared.contains("Cleared 1 finished job"), "unexpected: {cleared}");
    assert!(list_jobs(&conn).unwrap().is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}

fn conn_hand(conn: &Connection, name: &str) -> Hand {
    list_hands(conn).unwrap().into_iter().find(|h| h.name == name).unwrap()
}

#[test]
fn incident_approval_retract_and_amend_tools_work() {
    let dir = new_company_owner("Alex Rivera");
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let state = hire_hand(&dir, "Theo Park", "finance", "").unwrap();
    let theo = state.hands.iter().find(|h| h.name == "Theo Park").unwrap().clone();
    let conn = open_db(&dir).unwrap();

    // report_incident then list_incidents; long apology essays are refused.
    let long = "I am so sorry ".repeat(50);
    assert!(tools::dispatch_tool(&conn, &mara, "report_incident", &serde_json::json!({"detail": long})).is_err());
    let logged = tools::dispatch_tool(
        &conn,
        &mara,
        "report_incident",
        &serde_json::json!({"rule_text": "Never claim a message was sent.", "detail": "I said a draft went out when only an approval card existed."}),
    )
    .unwrap();
    assert!(logged.contains("Incident #1"));
    let list = tools::dispatch_tool(&conn, &mara, "list_incidents", &serde_json::json!({"limit": 5})).unwrap();
    assert!(list.contains("#1 Mara Chen"));
    assert!(list.contains("approval card existed"));
    // amend_incident keeps the original.
    let amended = tools::dispatch_tool(
        &conn,
        &mara,
        "amend_incident",
        &serde_json::json!({"incident": 1, "detail": "I described an approval card as sent."}),
    )
    .unwrap();
    assert!(amended.contains("original is kept"));
    let incident = list_incidents(&conn).unwrap()[0].clone();
    assert!(incident.amended);
    assert_eq!(incident.detail, "I described an approval card as sent.");
    assert_eq!(incident.original_detail, "I said a draft went out when only an approval card existed.");
    assert!(tools::dispatch_tool(&conn, &theo, "amend_incident", &serde_json::json!({"incident": 1, "detail": "Not mine."})).is_err());

    // list_approvals and retract_approval / amend a pending card.
    let out = tools::dispatch_tool(
        &conn,
        &mara,
        "request_approval",
        &serde_json::json!({"kind": "message", "title": "Reply to Northwind", "content": "Draft one."}),
    )
    .unwrap();
    assert!(out.contains("Approval #1"));
    let out = tools::dispatch_tool(
        &conn,
        &theo,
        "request_approval",
        &serde_json::json!({"kind": "other", "title": "Theo's card", "content": "Theo draft."}),
    )
    .unwrap();
    assert!(out.contains("Approval #2"));
    let listed = tools::dispatch_tool(&conn, &mara, "list_approvals", &serde_json::json!({"status": "pending"})).unwrap();
    assert!(listed.contains("#1 [pending] Reply to Northwind"));
    assert!(listed.contains("#2 [pending] Theo's card"));
    // A hand cannot retract another hand's card.
    assert!(tools::dispatch_tool(&conn, &theo, "retract_approval", &serde_json::json!({"approval": 1})).is_err());
    // Amend own pending card.
    let amended = tools::dispatch_tool(
        &conn,
        &mara,
        "retract_approval",
        &serde_json::json!({"approval": 1, "title": "Reply to Northwind (fixed)", "content": "Draft two, exact."}),
    )
    .unwrap();
    assert!(amended.contains("Amended pending approval #1"));
    let one = get_approval(&conn, 1).unwrap().unwrap();
    assert_eq!(one.status, "pending");
    assert_eq!(one.title, "Reply to Northwind (fixed)");
    assert_eq!(one.content, "Draft two, exact.");
    // Pull back the other pending card entirely.
    let pulled = tools::dispatch_tool(&conn, &theo, "retract_approval", &serde_json::json!({"approval": 2})).unwrap();
    assert!(pulled.contains("Retracted pending approval #2"));
    assert!(get_approval(&conn, 2).unwrap().is_none());
    // A decided card is locked.
    decide_approval(&dir, 1, Decision::Approve, None, "Alex Rivera").unwrap();
    let locked = tools::dispatch_tool(
        &conn,
        &mara,
        "retract_approval",
        &serde_json::json!({"approval": 1, "content": "Too late."}),
    )
    .unwrap_err();
    assert!(locked.contains("locked"), "unexpected: {locked}");
    assert_eq!(get_approval(&conn, 1).unwrap().unwrap().content, "Draft two, exact.");
    let history = tools::dispatch_tool(&conn, &mara, "list_approvals", &serde_json::json!({"status": "approved"})).unwrap();
    assert!(history.contains("#1 [approved] Reply to Northwind (fixed)"));
    assert!(history.contains("decided by Alex Rivera"));
    let _ = std::fs::remove_dir_all(&dir);
}

/* ----------------------------------------------------- 6. no fake work */

#[test]
fn replies_strip_tool_json_duplicate_jobs_fail_with_a_reason_and_sends_are_never_claimed() {
    // Unit: raw tool JSON in text is stripped, plain text stays.
    let raw = "I will add it.\n```json\n{\"name\":\"add_job\",\"arguments\":{\"title\":\"Secret\"}}\n```\n";
    let clean = sanitize_hand_reply(raw);
    assert_eq!(clean, "I will add it.");
    let inline = "Done. {\"name\":\"move_job\",\"arguments\":{\"job\":1,\"status\":\"doing\"}}";
    assert_eq!(sanitize_hand_reply(inline), "Done.");
    assert_eq!(sanitize_hand_reply("Just a plain reply."), "Just a plain reply.");

    let dir = new_company_owner("Alex Rivera");
    let state = hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();
    let mara = state.hands[0].clone();
    let state = add_job(&dir, "Introduce Flow", "Write the intro.", mara.id).unwrap();
    let job_id = state.jobs[0].id;

    // Duplicate jobs are refused with a plain reason.
    let conn = open_db(&dir).unwrap();
    let dup = tools::dispatch_tool(&conn, &mara, "add_job", &serde_json::json!({"title": "introduce flow"})).unwrap_err();
    assert!(dup.contains("already exists"), "unexpected: {dup}");
    assert_eq!(list_jobs(&conn).unwrap().len(), 1);

    // A failed move_job chip carries the plain reason.
    let bad = tools::dispatch_tool(&conn, &mara, "move_job", &serde_json::json!({"job": job_id, "status": "review"})).unwrap_err();
    let chip = tools::tool_chip("move_job", &serde_json::json!({"job": job_id, "status": "review"}), &format!("Tool move_job failed. Reason: {bad}"), false);
    assert_eq!(chip.label, "move job did not go through", "the chat chip never shows raw tool error text");
    assert!(!chip.label.contains("Unknown job status"), "raw reason stays out of chat: {}", chip.label);

    // Prompt forbids claiming a send and teaches short incidents.
    let prompt = system_prompt(&dir, &mara, "general", &state.hands, false);
    assert!(prompt.contains("There is no email or internet here."));
    assert!(prompt.contains("Never claim an email, message, post or payment was sent or went out."));
    assert!(prompt.contains("never spiral into apologies"));
    let _ = std::fs::remove_dir_all(&dir);
}

async fn send(dir: &std::path::Path, text: &str) {
    let sink: EventSink = Arc::new(|_| {});
    send_message(
        dir.to_path_buf(),
        "general".to_string(),
        text.to_string(),
        "req-v005".to_string(),
        sink,
        CancellationToken::new(),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn raw_tool_json_never_reaches_chat_and_a_failed_tool_gets_reason_then_retry() {
    let dir = new_company_owner("Alex Rivera");
    let state = hire_hand(&dir, "Spark", "marketing", "").unwrap();
    let spark = state.hands[0].clone();
    add_job(&dir, "Write the launch note", "", spark.id).unwrap();

    // Round 1: text with raw JSON mixed in; round 2: final plain reply.
    let (url, _) = spawn_mock(vec![
        text_reply("Here is the plan. {\"name\":\"add_job\",\"arguments\":{\"title\":\"Raw secret arg\"}}"),
        text_reply("The plan is ready."),
    ])
    .await;
    point_at(&dir, url);
    send(&dir, "hello there").await;
    let state = load_state(&dir).unwrap();
    let hand_msg = state.messages.iter().find(|m| m.role == "hand").expect("hand reply saved");
    assert!(hand_msg.content.contains("Here is the plan."));
    assert!(!hand_msg.content.contains("Raw secret arg"), "tool arguments must never reach chat: {}", hand_msg.content);
    assert!(!hand_msg.content.contains("arguments"));

    // Failed move_job: the hand gets the plain reason and retries; the chip keeps the reason.
    let (url, bodies) = spawn_mock(vec![
        tool_reply("move_job", &serde_json::json!({"job": 1, "status": "review"})),
        tool_reply("move_job", &serde_json::json!({"job": 1, "status": "doing"})),
        text_reply("Moved #1 to doing after fixing the status."),
    ])
    .await;
    point_at(&dir, url);
    let events: Arc<Mutex<Vec<ChatEvent>>> = Arc::new(Mutex::new(Vec::new()));
    let store = events.clone();
    let sink: EventSink = Arc::new(move |e| store.lock().unwrap().push(e));
    send_message(dir.clone(), "general".to_string(), "work your board".to_string(), "req-fail".to_string(), sink, CancellationToken::new()).await;
    let seen = bodies.lock().unwrap();
    assert!(seen.len() >= 2, "the hand must retry after the failed tool call");
    assert!(seen[1].contains("Tool move_job failed. Reason: Unknown job status: review"), "reason must reach the hand in plain words");
    assert!(seen[1].contains("try once more"));
    drop(seen);
    let state = load_state(&dir).unwrap();
    assert_eq!(state.jobs[0].status, "doing");
    let failed_chip = events
        .lock()
        .unwrap()
        .iter()
        .find_map(|e| match e {
            ChatEvent::Tool { label, .. } if label.contains("did not go through") => Some(label.clone()),
            _ => None,
        })
        .expect("failed chip is shown in plain words");
    assert_eq!(failed_chip, "move job did not go through");
    assert!(!failed_chip.contains("Unknown job status"), "raw tool error text never reaches chat: {failed_chip}");
    let _ = std::fs::remove_dir_all(&dir);
}
