use std::sync::atomic::{AtomicU64, Ordering};

use roster_core::machines::*;
use roster_core::playbooks::*;
use roster_core::*;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_dir(label: &str) -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v012-{label}-{}-{}-{}",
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
    create_company_with_owner(&dir, "Acme Studio", "We design brands.", "Invoices", "Alex Rivera").unwrap();
    dir
}

fn step(title: &str, kind: &str, target: &str, value: &str) -> PlaybookStep {
    PlaybookStep {
        id: String::new(),
        title: title.to_string(),
        kind: kind.to_string(),
        target: target.to_string(),
        value: value.to_string(),
        ask_first: false,
    }
}

#[derive(Default)]
struct MockDriver {
    calls: Vec<String>,
}

impl BrowserDriver for MockDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        self.calls.push(format!("open {url}"));
        Ok(url.to_string())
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
        Ok("12".to_string())
    }
    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        Ok(vec![0xFF, 0xD8, 0xFF, 0xE0, 1, 2, 3, 4])
    }
}

/// A driver with no page surface: the default screenshot method fails.
#[derive(Default)]
struct NoShotDriver;

impl BrowserDriver for NoShotDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        Ok(url.to_string())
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
        Ok("12".to_string())
    }
}

fn hire(dir: &std::path::Path, name: &str, position: &str) -> i64 {
    let state = hire_hand(dir, name, position, "").unwrap();
    state.hands.iter().find(|h| h.name == name).unwrap().id
}

fn state_hand_id(dir: &std::path::Path, name: &str) -> i64 {
    load_state(dir).unwrap().hands.iter().find(|h| h.name == name).unwrap().id
}

fn machine_of<'a>(state: &'a CompanyState, hand_id: i64) -> &'a MachineView {
    state.machines.iter().find(|m| m.hand_id == hand_id).expect("machine card exists")
}

/* ---------------------- 1. org chart renders real hands and hire history */

#[test]
fn org_chart_renders_real_hands_and_hire_history() {
    let dir = new_company();
    let ada = hire(&dir, "Ada Lane", "ops");
    hire(&dir, "Theo Park", "chief-of-staff");

    // Ada proposes Nova for real through the same tool a hand uses.
    let conn = open_db(&dir).unwrap();
    let ada_hand = get_hand(&conn, ada).unwrap().unwrap();
    let theo_id = state_hand_id(&dir, "Theo Park");
    let theo_hand = get_hand(&conn, theo_id).unwrap().unwrap();
    tools::dispatch_tool(
        &conn,
        &ada_hand,
        "open_candidate",
        &serde_json::json!({"position": "sales", "reason": "Quotes need an owner."}),
    )
    .unwrap();
    tools::dispatch_tool(
        &conn,
        &ada_hand,
        "propose_hire",
        &serde_json::json!({"candidate": 1, "name": "Nova Reed", "why": "Writes clear quotes."}),
    )
    .unwrap();
    tools::dispatch_tool(
        &conn,
        &theo_hand,
        "endorse_hire",
        &serde_json::json!({"candidate": 1, "decision": "endorse"}),
    )
    .unwrap();
    drop(conn);
    let state = load_state(&dir).unwrap();
    let card = state.approvals.iter().find(|a| a.kind == "hire" && a.status == "pending").unwrap();
    let state = decide_approval(&dir, card.id, Decision::Approve, None, "Alex Rivera").unwrap();

    let org = state.org.as_ref().expect("org chart is built from real hands");
    assert_eq!(org.owner_name, "Alex Rivera");
    assert_eq!(org.company_name, "Acme Studio");
    assert_eq!(org.hand_count, 3);
    let chief = org.chief.as_ref().expect("the Chief of Staff sits under the owner");
    assert_eq!(chief.name, "Theo Park");
    assert_eq!(chief.joined_line, "Hired by you");
    // Departments hold the other hands, with real role details.
    let dept_names: Vec<&str> = org.departments.iter().map(|d| d.name.as_str()).collect();
    assert!(dept_names.contains(&"Operations"));
    assert!(dept_names.contains(&"Revenue"));
    let nova = org.hands.iter().find(|h| h.name == "Nova Reed").expect("Nova is on the chart");
    assert_eq!(nova.title, "Sales");
    assert_eq!(nova.dept, "Revenue");
    assert_eq!(nova.hired_by, "Ada Lane");
    assert_eq!(nova.joined_line, "Nova Reed joined the team, hired by Ada Lane");
    assert!(!nova.duties.is_empty(), "the card shows real duties");
    assert_eq!(nova.machine.hand_name, "Nova Reed");
    assert!(nova.machine.has_machine);
    assert!(nova.machine.exists);
    // The hand's records are real counts.
    assert_eq!(state.hands.iter().find(|h| h.name == "Nova Reed").unwrap().hired_by, "Ada Lane");
    let ada_org = org.hands.iter().find(|h| h.name == "Ada Lane").unwrap();
    assert!(ada_org.records.audit >= 1, "Ada's records hold real audit rows");
    assert!(ada_org.machine.has_machine && ada_org.machine.exists, "Ada's card shows her real machine");
}

/* --------------------- 2. a machine card reads real folder numbers */

#[test]
fn machine_card_reads_real_folder_numbers() {
    let dir = new_company();
    let hand_id = hire(&dir, "Theo Park", "ops");
    let state = load_state(&dir).unwrap();
    let card = machine_of(&state, hand_id);
    assert!(card.has_machine, "hired hands get a machine");
    assert!(card.exists);
    assert!(card.enabled);
    assert!(card.folder_name.starts_with("acme-studio/"), "folder name includes company: {}", card.folder_name);
    assert!(card.folder_name.ends_with("theo-park"));
    let path = std::path::PathBuf::from(&card.path);
    assert!(path.is_dir(), "the folder really exists on disk");
    assert!(path.starts_with(dir.join("machines")));
    assert_eq!(card.files, 0);
    assert_eq!(card.bytes, 0);

    std::fs::write(path.join("note.txt"), b"hello!").unwrap();
    std::fs::create_dir_all(path.join("screenshots")).unwrap();
    std::fs::write(path.join("screenshots").join("a.jpg"), vec![9u8; 10]).unwrap();
    let state = load_state(&dir).unwrap();
    let card = machine_of(&state, hand_id);
    assert_eq!(card.files, 2, "the card reads the real file count");
    assert_eq!(card.bytes, 16, "the card reads the real bytes used");
    assert_eq!(card.browser_state, "Idle");

    let inspect = inspect_machine(&dir, hand_id).unwrap();
    assert_eq!(inspect.files.len(), 2);
    let note = inspect.files.iter().find(|f| f.name == "note.txt").unwrap();
    assert_eq!(note.size, 6);
    assert!(note.modified_at > 0);

    // A hand with no machine yet says so honestly.
    let dir2 = new_company();
    {
        let conn = open_db(&dir2).unwrap();
        hire_hand_with_role_conn(&conn, "Una Moss", "ops", "", None).unwrap();
    }
    let state = load_state(&dir2).unwrap();
    let pending = &state.machines[0];
    assert!(!pending.has_machine);
    assert_eq!(pending.browser_state, "No machine yet");
    let state = ensure_machine(&dir2, pending.hand_id, "you").unwrap();
    assert!(state.machines[0].has_machine);
    assert!(state.machines[0].exists);
    assert!(state.audit.iter().any(|a| a.kind == "machine" && a.action == "created"));
}

/* ------------------------- 3. reset clears only that hand */

#[test]
fn reset_clears_only_that_hand() {
    let dir = new_company();
    let first = hire(&dir, "Theo Park", "ops");
    let second = hire(&dir, "Mara Chen", "sales");
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(&dir, first, "First check", vec![step("Open", "open_site", "https://example.com/", "")]).unwrap();
    let first_book = state.playbooks.last().unwrap().id;
    let state = create_playbook(&dir, second, "Second check", vec![step("Open", "open_site", "https://example.com/", "")]).unwrap();
    let second_book = state.playbooks.last().unwrap().id;
    let mut driver = MockDriver::default();
    run_playbook(&dir, first_book, None, "manual", &mut driver).unwrap();
    run_playbook(&dir, second_book, None, "manual", &mut driver).unwrap();

    let state = load_state(&dir).unwrap();
    let first_dir = std::path::PathBuf::from(&machine_of(&state, first).path);
    let second_dir = std::path::PathBuf::from(&machine_of(&state, second).path);
    std::fs::write(first_dir.join("mine.txt"), b"data").unwrap();
    std::fs::write(second_dir.join("keep.txt"), b"data").unwrap();
    assert!(state.playbook_runs.iter().any(|r| r.hand_id == first));
    assert!(state.playbook_runs.iter().any(|r| r.hand_id == second));

    let state = reset_machine(&dir, first, "Alex Rivera").unwrap();
    let card = machine_of(&state, first);
    assert_eq!(card.files, 0, "the reset folder is empty");
    assert_eq!(card.bytes, 0);
    assert!(first_dir.is_dir(), "the folder itself stays");
    assert!(!first_dir.join("mine.txt").exists());
    assert!(second_dir.join("keep.txt").exists(), "the other hand's folder is untouched");
    assert!(state.playbook_runs.iter().all(|r| r.hand_id != first), "the hand's run history is cleared");
    assert!(state.playbook_runs.iter().any(|r| r.hand_id == second), "the other hand's runs stay");
    let row = state.audit.iter().find(|a| a.kind == "machine" && a.action == "reset").expect("reset audit row");
    assert!(row.summary.contains("Reset the machine"));
    assert_eq!(row.actor, "Alex Rivera");
}

/* --------------------- 4. a hand that is off refuses a run */

#[test]
fn hand_that_is_off_refuses_a_run() {
    let dir = new_company();
    let hand_id = hire(&dir, "Theo Park", "ops");
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(&dir, hand_id, "Daily check", vec![step("Open", "open_site", "https://example.com/", "")]).unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;

    let state = set_machine_enabled(&dir, hand_id, false, "Alex Rivera").unwrap();
    assert!(!machine_of(&state, hand_id).enabled);
    assert_eq!(machine_of(&state, hand_id).browser_state, "Off");
    assert!(state.audit.iter().any(|a| a.kind == "machine" && a.action == "switched_off"));

    let mut driver = MockDriver::default();
    let err = run_playbook_with(&dir, playbook_id, None, "manual", &mut driver, &RunControl::default()).unwrap_err();
    assert!(err.contains("is off"), "unexpected error: {err}");
    assert!(driver.calls.is_empty(), "an off machine touches no page");

    // Turning it back on lets the run work again.
    set_machine_enabled(&dir, hand_id, true, "Alex Rivera").unwrap();
    let state = run_playbook(&dir, playbook_id, None, "manual", &mut driver).unwrap();
    assert_eq!(state.playbook_runs[0].status, "done");
}

/* -------------- 5. a missing folder shows Recreate and recreates it */

#[test]
fn missing_folder_shows_recreate_and_recreates_it() {
    let dir = new_company();
    let hand_id = hire(&dir, "Theo Park", "ops");
    let state = load_state(&dir).unwrap();
    let path = std::path::PathBuf::from(&machine_of(&state, hand_id).path);
    std::fs::write(path.join("old.txt"), b"x").unwrap();
    std::fs::remove_dir_all(&path).unwrap();

    let state = load_state(&dir).unwrap();
    let card = machine_of(&state, hand_id);
    assert!(card.has_machine);
    assert!(!card.exists, "the card notices the missing folder");
    let error = card.error.clone().expect("the card says the folder was deleted");
    assert!(error.contains("deleted outside Roster"), "unexpected message: {error}");
    assert_eq!(card.files, 0);

    let state = ensure_machine(&dir, hand_id, "Alex Rivera").unwrap();
    let card = machine_of(&state, hand_id);
    assert!(card.exists, "Recreate makes the folder again");
    assert!(card.error.is_none());
    assert!(path.is_dir());
    assert!(!path.join("old.txt").exists(), "the recreated folder starts empty");
    let row = state.audit.iter().find(|a| a.kind == "machine" && a.action == "recreated").expect("recreate audit row");
    assert!(row.summary.contains("Recreated the machine folder"));
}

/* --------------------------- 6. screenshots are pruned to 20 */

#[test]
fn screenshots_are_pruned_to_20() {
    let dir = new_company();
    let hand_id = hire(&dir, "Theo Park", "ops");
    allow_site(&dir, "example.com").unwrap();
    let steps: Vec<PlaybookStep> = (0..25)
        .map(|i| step(&format!("Open page {i}"), "open_site", "https://example.com/", ""))
        .collect();
    let state = create_playbook(&dir, hand_id, "Many pages", steps).unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = MockDriver::default();
    let state = run_playbook(&dir, playbook_id, None, "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "done");
    assert!(run.steps.iter().all(|s| s.screenshot.starts_with("screenshots/run-")));
    let folder = std::path::PathBuf::from(&machine_of(&state, hand_id).path).join("screenshots");
    let mut names: Vec<String> = std::fs::read_dir(&folder)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().to_string())
        .collect();
    names.sort();
    assert_eq!(names.len(), 20, "only the last 20 screenshots stay");
    assert!(!names.iter().any(|n| n.contains("step-1.jpg")), "the oldest screenshot was pruned");
    assert!(names.iter().any(|n| n.contains("step-25.jpg")), "the newest screenshot stays");
    // The saved shot can be read back in the step list.
    let data = read_screenshot(&dir, hand_id, &run.steps[24].screenshot).unwrap();
    assert!(data.starts_with("data:image/jpeg;base64,"));
}

/* --------------------- 7. steps without a page have no screenshot */

#[test]
fn steps_without_a_page_have_no_screenshot() {
    let dir = new_company();
    let hand_id = hire(&dir, "Theo Park", "ops");
    let state = add_job(&dir, "Write it down", "A job for the record step", hand_id).unwrap();
    let job_id = state.jobs.iter().find(|j| j.title == "Write it down").unwrap().id;
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Page then record",
        vec![
            step("Open the page", "open_site", "https://example.com/", ""),
            step("Write the record", "write_record", "Page checked.", ""),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;

    // A driver with no page surface saves no screenshot at all.
    let mut plain = NoShotDriver;
    let state = run_playbook(&dir, playbook_id, Some(job_id), "manual", &mut plain).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "done");
    assert!(run.steps.iter().all(|s| s.screenshot.is_empty()), "no page, no screenshot");

    // A page driver saves shots for the browser step only; write_record has none.
    let state = create_playbook(
        &dir,
        hand_id,
        "Page then record again",
        vec![
            step("Open the page", "open_site", "https://example.com/", ""),
            step("Write the record", "write_record", "Page checked again.", ""),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = MockDriver::default();
    let state = run_playbook(&dir, playbook_id, Some(job_id), "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "done");
    assert!(run.steps[0].screenshot.starts_with("screenshots/run-"), "the page step has a screenshot");
    assert!(run.steps[1].screenshot.is_empty(), "the record step touches no page, so it has no screenshot");
}
