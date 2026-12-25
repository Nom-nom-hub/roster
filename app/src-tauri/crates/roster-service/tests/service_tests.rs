use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use roster_core::{add_job, create_company_with_owner, db::open_db, hire_hand, now_ms, PlaybookStep};
use roster_service::{read_pointer, run, ServiceClient};
use rusqlite::params;
use serde_json::{json, Value};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::SeqCst);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("roster-service-{label}-{}-{nanos}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Start the real service on a background thread. It listens on its own
/// loopback port and owns everything in the folder.
fn start_service(folder: &Path) -> ServiceClient {
    std::env::set_var("ROSTER_SERVICE_TICK_MS", "50");
    let f = folder.to_path_buf();
    thread::spawn(move || {
        let _ = run(f);
    });
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if let Ok(client) = ServiceClient::from_folder(folder) {
            if client.health().is_ok() {
                return client;
            }
        }
        if Instant::now() > deadline {
            panic!("the local service did not answer health in time");
        }
        thread::sleep(Duration::from_millis(30));
    }
}

fn stop_service(client: &ServiceClient) {
    let _ = client.shutdown();
    let deadline = Instant::now() + Duration::from_secs(4);
    while Instant::now() < deadline {
        if client.health().is_err() && read_pointer(&client.folder).is_err() {
            return;
        }
        thread::sleep(Duration::from_millis(30));
    }
}

fn raw_get(folder: &Path, path: &str, token: Option<&str>) -> String {
    let pointer = read_pointer(folder).unwrap();
    let mut stream = TcpStream::connect(("127.0.0.1", pointer.port)).unwrap();
    let token_line = token.map(|t| format!("x-roster-token: {t}\r\n")).unwrap_or_default();
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nContent-Length: 0\r\n{token_line}Connection: close\r\n\r\n",
        pointer.port
    );
    stream.write_all(request.as_bytes()).unwrap();
    let mut raw = String::new();
    stream.read_to_string(&mut raw).unwrap();
    raw
}

fn step(title: &str, kind: &str, target: &str) -> PlaybookStep {
    PlaybookStep {
        id: String::new(),
        title: title.to_string(),
        kind: kind.to_string(),
        target: target.to_string(),
        value: String::new(),
        ask_first: false,
    }
}

#[test]
fn service_starts_answers_health_and_refuses_missing_token() {
    let folder = temp_dir("health");
    let client = start_service(&folder);

    let health = client.health().unwrap();
    assert_eq!(health.get("version").and_then(|v| v.as_str()), Some("0.1.0"));
    assert!(health.get("pid").and_then(|v| v.as_u64()).unwrap_or(0) > 0);
    assert!(health.get("uptimeMs").is_some());
    assert!(health.get("databaseOpen").is_some());
    assert_eq!(health.get("state").and_then(|v| v.as_str()), Some("idle"));

    // A random web page has no token, so health and RPC are refused.
    let no_token = raw_get(&folder, "/health", None);
    assert!(no_token.starts_with("HTTP/1.1 401"), "missing token must be refused: {no_token}");
    assert!(no_token.contains("Missing or wrong local token"));
    let wrong_token = raw_get(&folder, "/health", Some("not-the-token"));
    assert!(wrong_token.starts_with("HTTP/1.1 401"), "wrong token must be refused: {wrong_token}");

    let good = raw_get(&folder, "/health", Some(&client.token));
    assert!(good.starts_with("HTTP/1.1 200"), "the token from service.json is accepted: {good}");
    assert!(good.contains("\"ok\":true"));

    // The pointer file holds the port and token inside the company folder.
    let pointer = read_pointer(&folder).unwrap();
    assert_eq!(pointer.port, client.port);
    assert_eq!(pointer.token, client.token);
    assert!(pointer.token.len() >= 32);

    stop_service(&client);
    fs::remove_dir_all(&folder).ok();
}

#[test]
fn app_client_loads_existing_company_data() {
    let folder = temp_dir("existing");
    create_company_with_owner(
        &folder,
        "Acme Studio",
        "We design brands for small shops.",
        "Invoices and follow-ups",
        "Alex Rivera",
    )
    .unwrap();
    let state = hire_hand(&folder, "Mara Chen", "ops", "").unwrap();
    let hand_id = state.hands[0].id;
    add_job(&folder, "Daily order check", "Check the order dashboard", hand_id).unwrap();

    let client = start_service(&folder);
    let state = client.rpc("load_state", json!({})).unwrap();
    assert_eq!(
        state.pointer("/company/name").and_then(|v| v.as_str()),
        Some("Acme Studio")
    );
    assert_eq!(state.pointer("/company/ownerName").and_then(|v| v.as_str()), Some("Alex Rivera"));
    let hands = state.get("hands").and_then(|v| v.as_array()).unwrap();
    assert_eq!(hands.len(), 1);
    assert_eq!(hands[0].get("name").and_then(|v| v.as_str()), Some("Mara Chen"));
    let jobs = state.get("jobs").and_then(|v| v.as_array()).unwrap();
    assert_eq!(jobs.len(), 1);
    assert_eq!(
        jobs[0].get("title").and_then(|v| v.as_str()),
        Some("Daily order check")
    );

    stop_service(&client);
    fs::remove_dir_all(&folder).ok();
}

#[test]
fn scheduled_job_runs_with_no_window() {
    let folder = temp_dir("schedule");
    let client = start_service(&folder);

    let created = client
        .rpc(
            "create_company",
            json!({
                "input": {
                    "folder": folder.to_string_lossy(),
                    "name": "Acme Studio",
                    "does": "We design brands.",
                    "offPlate": "Invoices",
                    "ownerName": "Alex Rivera"
                }
            }),
        )
        .unwrap();
    assert_eq!(created.pointer("/company/name").and_then(|v| v.as_str()), Some("Acme Studio"));

    let hired = client
        .rpc("hire_hand", json!({ "name": "Mara Chen", "position": "ops", "model": "" }))
        .unwrap();
    let hand_id = hired.pointer("/hands/0/id").and_then(|v| v.as_i64()).unwrap();
    let with_job = client
        .rpc(
            "add_job",
            json!({ "title": "Daily order check", "detail": "Check orders", "ownerId": hand_id }),
        )
        .unwrap();
    let jobs = with_job.get("jobs").and_then(|v| v.as_array()).unwrap();
    let job_id = jobs
        .iter()
        .find(|j| j.get("title").and_then(|v| v.as_str()) == Some("Daily order check"))
        .and_then(|j| j.get("id"))
        .and_then(|v| v.as_i64())
        .unwrap();
    let with_playbook = client
        .rpc(
            "create_playbook",
            json!({
                "handId": hand_id,
                "name": "Order check",
                "steps": [step("Write the record", "write_record", "Orders checked")]
            }),
        )
        .unwrap();
    let playbook_id = with_playbook
        .get("playbooks")
        .and_then(|v| v.as_array())
        .and_then(|list| list.last())
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_i64())
        .unwrap();
    client
        .rpc(
            "save_job_schedule",
            json!({
                "jobId": job_id,
                "playbookId": playbook_id,
                "kind": "hours",
                "everyHours": 1,
                "atTime": "",
                "tzOffsetMin": 60
            }),
        )
        .unwrap();

    // Make the schedule due now. No window is open: only the service process runs.
    {
        let conn = open_db(&folder).unwrap();
        conn.execute(
            "UPDATE job_schedules SET next_run_at = ?1 WHERE job_id = ?2",
            params![now_ms() - 30_000, job_id],
        )
        .unwrap();
    }

    let deadline = Instant::now() + Duration::from_secs(6);
    let mut ran = None;
    while Instant::now() < deadline {
        let state = client.rpc("load_state", json!({})).unwrap();
        let audit = state.get("audit").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        let has_audit = audit
            .iter()
            .any(|a| a.get("action").and_then(|v| v.as_str()) == Some("schedule_ran"));
        let runs: Vec<Value> = state
            .get("playbookRuns")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.get("trigger").and_then(|v| v.as_str()) == Some("schedule"))
            .collect();
        if has_audit && !runs.is_empty() {
            ran = Some((state, runs[0].clone()));
            break;
        }
        thread::sleep(Duration::from_millis(60));
    }
    let (state, run) = ran.expect("the scheduled playbook must run from the service ticker alone");
    assert_eq!(run.get("status").and_then(|v| v.as_str()), Some("done"));
    let job = state
        .get("jobs")
        .and_then(|v| v.as_array())
        .unwrap()
        .iter()
        .find(|j| j.get("id").and_then(|v| v.as_i64()) == Some(job_id))
        .unwrap();
    let comments = job.get("comments").and_then(|v| v.as_array()).unwrap();
    assert!(
        comments
            .iter()
            .any(|c| c.get("content").and_then(|v| v.as_str()).unwrap_or("").contains("Orders checked")),
        "the scheduled run writes its result on the job"
    );

    stop_service(&client);
    fs::remove_dir_all(&folder).ok();
}

#[test]
fn missed_schedule_catches_up_on_next_start_and_logs_it() {
    let folder = temp_dir("catchup");
    let client = start_service(&folder);
    let created = client
        .rpc(
            "create_company",
            json!({
                "input": {
                    "folder": folder.to_string_lossy(),
                    "name": "Acme Studio",
                    "does": "We design brands.",
                    "offPlate": "Invoices",
                    "ownerName": "Alex Rivera"
                }
            }),
        )
        .unwrap();
    assert_eq!(created.pointer("/company/name").and_then(|v| v.as_str()), Some("Acme Studio"));
    let hired = client
        .rpc("hire_hand", json!({ "name": "Mara Chen", "position": "ops", "model": "" }))
        .unwrap();
    let hand_id = hired.pointer("/hands/0/id").and_then(|v| v.as_i64()).unwrap();
    let with_job = client
        .rpc("add_job", json!({ "title": "Daily order check", "detail": "Check orders", "ownerId": hand_id }))
        .unwrap();
    let job_id = with_job
        .get("jobs")
        .and_then(|v| v.as_array())
        .and_then(|jobs| jobs.iter().find(|j| j.get("title").and_then(|v| v.as_str()) == Some("Daily order check")))
        .and_then(|j| j.get("id"))
        .and_then(|v| v.as_i64())
        .unwrap();
    let with_playbook = client
        .rpc(
            "create_playbook",
            json!({
                "handId": hand_id,
                "name": "Order check",
                "steps": [step("Write the record", "write_record", "Orders checked")]
            }),
        )
        .unwrap();
    let playbook_id = with_playbook
        .get("playbooks")
        .and_then(|v| v.as_array())
        .and_then(|list| list.last())
        .and_then(|p| p.get("id"))
        .and_then(|v| v.as_i64())
        .unwrap();
    client
        .rpc(
            "save_job_schedule",
            json!({
                "jobId": job_id,
                "playbookId": playbook_id,
                "kind": "hours",
                "everyHours": 1,
                "atTime": "",
                "tzOffsetMin": 60
            }),
        )
        .unwrap();
    stop_service(&client);

    // The machine was off when the schedule was due.
    {
        let conn = open_db(&folder).unwrap();
        conn.execute(
            "UPDATE job_schedules SET next_run_at = ?1 WHERE job_id = ?2",
            params![now_ms() - 90 * 60 * 1000, job_id],
        )
        .unwrap();
    }
    let restarted = start_service(&folder);
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut late_run = false;
    while Instant::now() < deadline {
        let state = restarted.rpc("load_state", json!({})).unwrap();
        let runs = state.get("playbookRuns").and_then(|v| v.as_array()).cloned().unwrap_or_default();
        if runs.iter().any(|r| {
            r.get("trigger").and_then(|v| v.as_str()) == Some("catchup")
                && r.get("late").and_then(|v| v.as_bool()) == Some(true)
                && r.get("status").and_then(|v| v.as_str()) == Some("done")
        }) {
            late_run = true;
            break;
        }
        thread::sleep(Duration::from_millis(50));
    }
    assert!(late_run, "a missed schedule must run on the next service start and be marked late");
    let log = fs::read_to_string(folder.join("service.log")).unwrap_or_default();
    assert!(log.contains("Missed schedules were caught up"), "the startup catch-up is logged: {log}");
    stop_service(&restarted);
    fs::remove_dir_all(&folder).ok();
}

#[test]
fn data_survives_service_restart() {
    let folder = temp_dir("restart");
    let client = start_service(&folder);
    client
        .rpc(
            "create_company",
            json!({
                "input": {
                    "folder": folder.to_string_lossy(),
                    "name": "Acme Studio",
                    "does": "We design brands.",
                    "offPlate": "Invoices",
                    "ownerName": "Alex Rivera"
                }
            }),
        )
        .unwrap();
    client.rpc("add_rule", json!({ "text": "Always confirm prices in writing." })).unwrap();
    client.rpc("hire_hand", json!({ "name": "Mara Chen", "position": "ops", "model": "" })).unwrap();
    stop_service(&client);

    let restarted = start_service(&folder);
    let state = restarted.rpc("load_state", json!({})).unwrap();
    assert_eq!(state.pointer("/company/name").and_then(|v| v.as_str()), Some("Acme Studio"));
    let rules = state.get("rules").and_then(|v| v.as_array()).unwrap();
    assert!(rules.iter().any(|r| r.get("text").and_then(|v| v.as_str()) == Some("Always confirm prices in writing.")));
    let hands = state.get("hands").and_then(|v| v.as_array()).unwrap();
    assert_eq!(hands.len(), 1);
    assert_eq!(hands[0].get("name").and_then(|v| v.as_str()), Some("Mara Chen"));

    stop_service(&restarted);
    fs::remove_dir_all(&folder).ok();
}

#[test]
fn new_company_uses_local_ollama_and_chat_says_when_no_model_is_set() {
    let folder = temp_dir("nomodel");
    let client = start_service(&folder);
    let created = client
        .rpc(
            "create_company",
            json!({
                "input": {
                    "folder": folder.to_string_lossy(),
                    "name": "Acme Studio",
                    "does": "We design brands.",
                    "offPlate": "Invoices",
                    "ownerName": "Alex Rivera"
                }
            }),
        )
        .unwrap();
    assert_eq!(
        created.pointer("/settings/baseUrl").and_then(|v| v.as_str()),
        Some("http://127.0.0.1:11434/v1")
    );
    assert_eq!(created.pointer("/settings/model").and_then(|v| v.as_str()), Some(""));
    assert_eq!(created.pointer("/settings/apiKey").and_then(|v| v.as_str()), Some(""));
    client
        .rpc("hire_hand", json!({ "name": "Mara Chen", "position": "ops", "model": "" }))
        .unwrap();

    let mut events = Vec::new();
    client
        .send_message(
            &json!({ "requestId": "r-nomodel", "channel": "general", "text": "Hello?" }),
            |event| events.push(event.to_string()),
        )
        .unwrap();
    assert!(
        events.iter().any(|e| e.contains("No model is selected yet")),
        "the service must say plainly what is missing: {events:?}"
    );

    stop_service(&client);
    fs::remove_dir_all(&folder).ok();
}

#[test]
fn app_gets_plain_line_when_service_is_down() {
    let folder = temp_dir("down");
    let err = ServiceClient::from_folder(&folder).unwrap_err();
    assert!(err.contains("The local service is not running"), "a missing service gives a plain line: {err}");

    create_company_with_owner(&folder, "Acme Studio", "We design brands.", "Invoices", "").unwrap();
    let client = start_service(&folder);
    stop_service(&client);
    // A stale client keeps the old address. The service is down now.
    let health = client.health().unwrap_err();
    assert!(health.contains("The local service is not running"), "a stopped service gives a plain line: {health}");

    fs::remove_dir_all(&folder).ok();
}
