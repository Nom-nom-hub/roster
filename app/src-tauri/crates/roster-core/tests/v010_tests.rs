use std::sync::atomic::{AtomicU64, Ordering};

use roster_core::playbooks::*;
use roster_core::*;
use rusqlite::{params, Connection};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v010-{label}-{}-{}-{}",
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
    let dir = temp_dir("company");
    create_company_with_owner(
        &dir,
        "Acme Studio",
        "We design brands for small shops.",
        "Invoices and follow-ups",
        "Alex Rivera",
    )
    .unwrap();
    dir
}

/// A local test driver. It records every call and can fail one button on
/// purpose, so tests prove a failing step is never reported as done.
#[derive(Default)]
struct MockDriver {
    calls: Vec<String>,
    fail_click: Option<String>,
    number: String,
}

impl BrowserDriver for MockDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        self.calls.push(format!("open {url}"));
        Ok(url.to_string())
    }
    fn page_text(&mut self) -> Result<String, String> {
        self.calls.push("text".to_string());
        Ok("Example Domain".to_string())
    }
    fn fill(&mut self, field: &str, value: &str) -> Result<(), String> {
        self.calls.push(format!("fill {field}={value}"));
        Ok(())
    }
    fn wait_for(&mut self, condition: &str, _timeout_ms: u64) -> Result<(), String> {
        self.calls.push(format!("wait {condition}"));
        Ok(())
    }
    fn click(&mut self, label: &str) -> Result<(), String> {
        self.calls.push(format!("click {label}"));
        if self.fail_click.as_deref() == Some(label) {
            Err(format!("The button \"{label}\" was not found on the page."))
        } else {
            Ok(())
        }
    }
    fn read_number(&mut self, what: &str) -> Result<String, String> {
        self.calls.push(format!("read {what}"));
        Ok(if self.number.is_empty() { "42".to_string() } else { self.number.clone() })
    }
}

fn step(title: &str, kind: &str, target: &str, value: &str, ask_first: bool) -> PlaybookStep {
    PlaybookStep {
        id: String::new(),
        title: title.to_string(),
        kind: kind.to_string(),
        target: target.to_string(),
        value: value.to_string(),
        ask_first,
    }
}

fn setup_hand_job(dir: &std::path::Path) -> (i64, i64) {
    let state = hire_hand(dir, "Mara Chen", "ops", "").unwrap();
    let hand_id = state.hands[0].id;
    let state = add_job(dir, "Daily order check", "Check the order dashboard", hand_id).unwrap();
    let job_id = state.jobs.iter().find(|j| j.title == "Daily order check").unwrap().id;
    (hand_id, job_id)
}

/* ------------------------------------- 1. a 3-step playbook runs to the end */

#[test]
fn three_step_playbook_runs_to_the_end() {
    let dir = new_company();
    let (hand_id, job_id) = setup_hand_job(&dir);
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Order check",
        vec![
            step("Open the order page", "open_site", "https://example.com/orders", "", false),
            step("Search orders", "fill_field", "Search", "today", false),
            step("Read the overdue count", "read_number", "Overdue count", "", false),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = MockDriver::default();
    let state = run_playbook(&dir, playbook_id, Some(job_id), "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "done", "the run must reach the end");
    assert_eq!(run.current_step, 3);
    assert!(run.steps.iter().all(|s| s.status == "done"));
    assert_eq!(driver.calls.len(), 3);
    assert_eq!(run.current_url, "https://example.com/orders");
    assert!(run.result.contains("3 of 3"));
    // Every run and result is on the Audit page with who and when.
    let actions: Vec<String> = state
        .audit
        .iter()
        .filter(|a| a.kind == "playbook")
        .map(|a| a.action.clone())
        .collect();
    assert!(actions.contains(&"run_started".to_string()));
    assert!(actions.contains(&"run_finished".to_string()));
    let finished = state.audit.iter().find(|a| a.action == "run_finished").unwrap();
    assert_eq!(finished.actor, "Mara Chen");
    assert!(finished.at > 0);
}

/* -------------------------- 2. a failing step stops with that step named */

#[test]
fn failing_step_stops_with_the_step_named() {
    let dir = new_company();
    let (hand_id, _job_id) = setup_hand_job(&dir);
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Order check",
        vec![
            step("Open the order page", "open_site", "https://example.com/orders", "", false),
            step("Click submit", "click_button", "Submit order", "", false),
            step("Read the total", "read_number", "Total", "", false),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = MockDriver {
        fail_click: Some("Submit order".to_string()),
        ..Default::default()
    };
    let state = run_playbook(&dir, playbook_id, None, "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "failed");
    assert_eq!(run.failed_step, "2. Click submit", "the failed step must be named");
    assert!(run.result.contains("Step 2 (Click submit) failed"));
    assert_eq!(run.steps[0].status, "done");
    assert_eq!(run.steps[1].status, "failed");
    assert_eq!(run.steps[2].status, "pending", "a failing step stops the run");
    assert_eq!(driver.calls.len(), 2, "the third step never ran");
    assert!(state.audit.iter().any(|a| a.action == "run_failed"));
    assert!(!state.audit.iter().any(|a| a.action == "run_finished"));
}

/* ------------------- 3. an ask-first step pauses and only continues on approve */

#[test]
fn ask_first_step_pauses_and_only_continues_on_approve() {
    let dir = new_company();
    let (hand_id, job_id) = setup_hand_job(&dir);
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Order check",
        vec![
            step("Open the order page", "open_site", "https://example.com/orders", "", false),
            step("Submit the order", "click_button", "Submit order", "", true),
            step("Read the total", "read_number", "Total", "", false),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = MockDriver::default();
    let state = run_playbook(&dir, playbook_id, Some(job_id), "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap().clone();
    assert_eq!(run.status, "paused");
    assert_eq!(run.current_step, 1);
    assert_eq!(run.steps[1].status, "paused");
    assert_eq!(driver.calls, vec!["open https://example.com/orders"], "nothing after the pause ran");
    let card = state.approvals.iter().find(|a| a.kind == "playbook").expect("a card must be raised");
    assert_eq!(card.status, "pending");
    assert_eq!(card.playbook_run_id, Some(run.id));
    assert!(card.content.contains("Page: https://example.com/orders"), "the card names the exact page");
    assert!(card.content.contains("Action: Click \"Submit order\""), "the card names the exact action");
    assert!(card.job_id == Some(job_id));
    assert!(state.audit.iter().any(|a| a.action == "run_paused"));

    // Approve: the run continues from the paused step.
    let state = approve_approval(&dir, card.id, "Alex Rivera", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.id == run.id).unwrap();
    assert_eq!(run.status, "done", "the run must finish after approval");
    assert_eq!(run.steps[1].status, "done");
    assert_eq!(run.steps[2].status, "done");
    assert_eq!(driver.calls.len(), 3);
    let card = state.approvals.iter().find(|a| a.id == card.id).unwrap();
    assert_eq!(card.status, "approved");
    assert!(state.audit.iter().any(|a| a.action == "run_approved" && a.actor == "Alex Rivera"));

    // A discarded card stops the run instead of continuing.
    let state = run_playbook(&dir, playbook_id, Some(job_id), "manual", &mut driver).unwrap();
    let paused = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap().clone();
    assert_eq!(paused.status, "paused");
    let card = state
        .approvals
        .iter()
        .filter(|a| a.kind == "playbook" && a.status == "pending")
        .max_by_key(|a| a.id)
        .unwrap();
    let before = driver.calls.len();
    let state = discard_approval(&dir, card.id, "Alex Rivera").unwrap();
    let stopped = state.playbook_runs.iter().find(|r| r.id == paused.id).unwrap();
    assert_eq!(stopped.status, "stopped");
    assert_eq!(driver.calls.len(), before, "no step runs after a discard");
    assert!(state.audit.iter().any(|a| a.action == "run_stopped"));
}

/* ------------- 4. schedule catch-up runs once and reports that it ran late */

#[test]
fn schedule_catch_up_runs_once_and_reports_late() {
    let dir = new_company();
    let (hand_id, job_id) = setup_hand_job(&dir);
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Order check",
        vec![
            step("Open the order page", "open_site", "https://example.com/orders", "", false),
            step("Write the record", "write_record", "Orders checked", "", false),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let now = now_ms();
    let state = save_job_schedule(&dir, job_id, playbook_id, "hours", 24, "", 60).unwrap();
    let schedule = state.jobs.iter().find(|j| j.id == job_id).unwrap().schedule.clone().unwrap();
    assert!(schedule.next_run_at >= now + 24 * 60 * 60 * 1000);
    assert!(schedule.next_run_at <= now + 24 * 60 * 60 * 1000 + 5000);
    // Pretend the app was closed when the run was due.
    {
        let conn = open_db(&dir).unwrap();
        conn.execute(
            "UPDATE job_schedules SET next_run_at = ?1 WHERE job_id = ?2",
            params![now - 26 * 60 * 60 * 1000, job_id],
        )
        .unwrap();
    }
    let mut driver = MockDriver::default();
    let state = run_due_schedules(&dir, now, true, &mut driver).unwrap();
    let runs: Vec<_> = state.playbook_runs.iter().filter(|r| r.trigger == "catchup").collect();
    assert_eq!(runs.len(), 1, "catch-up must run exactly once");
    assert!(runs[0].late, "the catch-up run is marked late");
    assert_eq!(runs[0].status, "done");
    let job = state.jobs.iter().find(|j| j.id == job_id).unwrap();
    let schedule = job.schedule.as_ref().unwrap();
    assert!(schedule.last_result.starts_with("Ran late."), "the schedule says it ran late");
    assert_eq!(schedule.last_status, "done");
    assert!(schedule.next_run_at > now, "the next run moves into the future");
    assert!(job.comments.iter().any(|c| c.content.contains("ran late")), "the result is written on the job");
    assert!(state.audit.iter().any(|a| a.action == "schedule_ran" && a.summary.contains("late")));

    // Opening again at the same time must not run it a second time.
    let state = run_due_schedules(&dir, now, true, &mut driver).unwrap();
    assert_eq!(state.playbook_runs.iter().filter(|r| r.trigger == "catchup").count(), 1);

    // A daily schedule fires at the local time asked for.
    let at = next_run_after("daily", 0, "09:30", 120, now).unwrap();
    let local = at + 120 * 60 * 1000;
    let day = 24 * 60 * 60 * 1000;
    let minute_of_day = (local.rem_euclid(day)) / 60000;
    assert_eq!(minute_of_day, 9 * 60 + 30);
    assert!(at > now);
}

/* --------------------------- 5. a blocked site is refused before it runs */

#[test]
fn blocked_site_is_refused_and_asks_to_allow_it() {
    let dir = new_company();
    let (hand_id, _job_id) = setup_hand_job(&dir);
    let state = create_playbook(
        &dir,
        hand_id,
        "Order check",
        vec![step("Open the order page", "open_site", "https://blocked.example/orders", "", false)],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = MockDriver::default();
    let state = run_playbook(&dir, playbook_id, None, "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "refused");
    assert_eq!(run.needs_allow_host.as_deref(), Some("blocked.example"));
    assert_eq!(run.steps[0].status, "refused");
    assert!(run.result.contains("not on the allowed sites list"));
    assert!(driver.calls.is_empty(), "the driver must not touch a blocked site");
    assert!(state.audit.iter().any(|a| a.action == "run_refused"));
    assert!(state.allowed_sites.is_empty(), "the allowlist ships off by default");

    // Allowing the site lets the same playbook run.
    let state = allow_site(&dir, "blocked.example").unwrap();
    assert_eq!(state.allowed_sites.len(), 1);
    let state = run_playbook(&dir, playbook_id, None, "manual", &mut driver).unwrap();
    let last = state.playbook_runs.iter().filter(|r| r.playbook_id == playbook_id).max_by_key(|r| r.id).unwrap();
    assert_eq!(last.status, "done");
    assert_eq!(driver.calls.len(), 1);
}

/* ------------------------------ 6. run records survive a restart */

#[test]
fn run_records_survive_restart() {
    let dir = new_company();
    let (hand_id, job_id) = setup_hand_job(&dir);
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Order check",
        vec![
            step("Open the order page", "open_site", "https://example.com/orders", "", false),
            step("Write the record", "write_record", "Checked at noon", "", false),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = MockDriver::default();
    let state = run_playbook(&dir, playbook_id, Some(job_id), "manual", &mut driver).unwrap();
    let run_id = state.playbook_runs.last().unwrap().id;
    save_job_schedule(&dir, job_id, playbook_id, "daily", 0, "09:30", -300).unwrap();
    allow_site(&dir, "https://second.example/path").unwrap();

    // Reopen the company folder from disk, as a fresh launch does.
    let loaded = load_state(&dir).unwrap();
    let run = loaded.playbook_runs.iter().find(|r| r.id == run_id).expect("the run must survive a restart");
    assert_eq!(run.status, "done");
    assert_eq!(run.current_step, 2);
    assert_eq!(run.steps.len(), 2);
    assert!(run.steps.iter().all(|s| s.status == "done"));
    assert!(!run.result.is_empty());
    let playbook = loaded.playbooks.iter().find(|p| p.id == playbook_id).unwrap();
    assert_eq!(playbook.name, "Order check");
    assert_eq!(playbook.steps.len(), 2);
    let job = loaded.jobs.iter().find(|j| j.id == job_id).unwrap();
    assert_eq!(job.schedule.as_ref().unwrap().at_time, "09:30");
    assert!(loaded.allowed_sites.iter().any(|s| s.host == "second.example"));
    assert!(loaded.allowed_sites.iter().all(|s| s.host != "https://second.example/path"));

    // The record written by the step is still on the job.
    let conn: Connection = open_db(&dir).unwrap();
    let comments: i64 = conn
        .query_row("SELECT COUNT(*) FROM job_comments WHERE job_id = ?1 AND content LIKE '%Checked at noon%'", params![job_id], |r| r.get(0))
        .unwrap();
    assert_eq!(comments, 1);
}

/* ------------------------- edits: rename, reorder, delete steps and playbooks */

#[test]
fn playbook_steps_can_be_reordered_renamed_and_deleted() {
    let dir = new_company();
    let (hand_id, _job_id) = setup_hand_job(&dir);
    let state = create_playbook(
        &dir,
        hand_id,
        "Draft",
        vec![
            step("One", "open_site", "https://example.com", "", false),
            step("Two", "click_button", "Go", "", false),
        ],
    )
    .unwrap();
    let id = state.playbooks.last().unwrap().id;
    let state = update_playbook(
        &dir,
        id,
        "Renamed",
        vec![
            step("Two renamed", "click_button", "Go", "", false),
            step("One", "open_site", "https://example.com", "", false),
        ],
    )
    .unwrap();
    let pb = state.playbooks.iter().find(|p| p.id == id).unwrap();
    assert_eq!(pb.name, "Renamed");
    assert_eq!(pb.steps[0].title, "Two renamed");
    // An unknown kind and an empty step list are refused in plain words.
    let err = update_playbook(&dir, id, "Renamed", vec![]).unwrap_err();
    assert!(err.contains("at least one step"));
    let err = update_playbook(&dir, id, "Renamed", vec![step("X", "teleport", "a", "", false)]).unwrap_err();
    assert!(err.contains("unknown kind"));
    let state = delete_playbook(&dir, id).unwrap();
    assert!(state.playbooks.iter().all(|p| p.id != id));
}
