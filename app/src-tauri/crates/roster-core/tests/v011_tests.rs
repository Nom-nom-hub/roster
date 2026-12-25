use std::collections::HashMap;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use roster_core::playbooks::*;
use roster_core::*;

const TEST_PAGE: &str = r#"<!doctype html>
<html><head><title>Order desk test page</title></head>
<body>
<h1>Order desk</h1>
<label for="search">Search</label>
<input id="search" name="Search" value="">
<button type="button" id="submit">Submit order</button>
<p>Overdue count: <span data-read="Overdue count">12</span></p>
</body></html>"#;

/// Serve one fixed HTML page on 127.0.0.1 for the length of the test.
fn start_test_page() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").expect("bind local test page");
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut buf = [0u8; 2048];
            let _ = stream.read(&mut buf);
            let body = TEST_PAGE.as_bytes();
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(body);
            let _ = stream.flush();
        }
    });
    format!("http://127.0.0.1:{port}/orders")
}

fn strip_tags(html: &str) -> String {
    let mut out = String::new();
    let mut in_tag = false;
    for ch in html.chars() {
        match ch {
            '<' => in_tag = true,
            '>' => {
                in_tag = false;
                out.push(' ');
            }
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// A small driver over a real local HTTP page. It runs the same check/report
/// contract as the Windows WebView2 driver: open a real page over HTTP, find
/// fields and buttons in the served HTML, and read a number from the page.
struct LocalPageDriver {
    allowed: Vec<String>,
    html: String,
    filled: HashMap<String, String>,
    calls: Vec<String>,
}

impl LocalPageDriver {
    fn new(allowed: &[&str]) -> Self {
        Self {
            allowed: allowed.iter().map(|s| s.to_string()).collect(),
            html: String::new(),
            filled: HashMap::new(),
            calls: Vec::new(),
        }
    }
}

impl BrowserDriver for LocalPageDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        // Same safety gate the real driver uses: http/https, allowlist, no local paths.
        let clean = check_navigation_url(url, &self.allowed)?;
        let rest = clean.strip_prefix("http://").ok_or("test page is plain http")?;
        let (host_port, path) = rest.split_once('/').unwrap_or((rest, ""));
        let mut stream = std::net::TcpStream::connect(host_port)
            .map_err(|e| format!("The test page did not answer: {e}"))?;
        let request = format!("GET /{path} HTTP/1.1\r\nHost: {host_port}\r\nConnection: close\r\n\r\n");
        stream.write_all(request.as_bytes()).map_err(|e| e.to_string())?;
        let mut raw = String::new();
        stream.read_to_string(&mut raw).map_err(|e| e.to_string())?;
        let (head, body) = raw.split_once("\r\n\r\n").ok_or("bad HTTP answer")?;
        if !head.starts_with("HTTP/1.1 200") {
            return Err(format!("The test page answered with an error: {}", head.lines().next().unwrap_or("")));
        }
        self.html = body.to_string();
        self.calls.push(format!("open {clean}"));
        Ok(clean)
    }

    fn page_text(&mut self) -> Result<String, String> {
        if self.html.is_empty() {
            return Err("No page is open.".to_string());
        }
        self.calls.push("text".to_string());
        Ok(strip_tags(&self.html))
    }

    fn fill(&mut self, field: &str, value: &str) -> Result<(), String> {
        let want = field.trim().to_lowercase();
        let lower = self.html.to_lowercase();
        let name = format!("name=\"{want}\"");
        let id = format!("id=\"{want}\"");
        if !lower.contains(&name) && !lower.contains(&id) {
            return Err(format!("The field \"{field}\" was not found on the page."));
        }
        self.filled.insert(want, value.to_string());
        self.calls.push(format!("fill {field}={value}"));
        Ok(())
    }

    fn click(&mut self, label: &str) -> Result<(), String> {
        let want = label.trim().to_lowercase();
        let button = format!(">{want}</button>");
        if !self.html.to_lowercase().replace(" ", "").contains(&button.replace(" ", "")) {
            return Err(format!("The button \"{label}\" was not found on the page."));
        }
        self.calls.push(format!("click {label}"));
        Ok(())
    }

    fn wait_for(&mut self, condition: &str, _timeout_ms: u64) -> Result<(), String> {
        let text = self.page_text()?;
        if text.to_lowercase().contains(&condition.trim().to_lowercase()) {
            Ok(())
        } else {
            Err(format!("The page did not show \"{condition}\"."))
        }
    }

    fn read_number(&mut self, what: &str) -> Result<String, String> {
        let marker = format!("data-read=\"{}\"", what.trim());
        let start = self.html.find(&marker).ok_or_else(|| {
            format!("No number was found for \"{what}\" on the page.")
        })?;
        let rest = &self.html[start + marker.len()..];
        let inner = rest.split_once('>').map(|(_, r)| r).unwrap_or(rest);
        let text = inner.split('<').next().unwrap_or("");
        let digits: String = text
            .chars()
            .filter(|c| c.is_ascii_digit() || *c == '.' || *c == '-')
            .collect();
        if digits.is_empty() {
            return Err(format!("No number was found for \"{what}\" on the page."));
        }
        self.calls.push(format!("read {what}={digits}"));
        Ok(digits)
    }
}

fn temp_dir(label: &str) -> std::path::PathBuf {
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-v011-{label}-{}-{}-{}",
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

fn setup_hand(dir: &std::path::Path) -> i64 {
    let state = hire_hand(dir, "Mara Chen", "ops", "").unwrap();
    state.hands[0].id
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

/* ------------------- 1. open, fill and read against a real local test page */

#[test]
fn local_page_run_opens_fills_and_reads_end_to_end() {
    let dir = new_company();
    let hand_id = setup_hand(&dir);
    let url = start_test_page();
    // The local test page host has to be on the allowlist, like any other site.
    allow_site(&dir, "127.0.0.1").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Order desk check",
        vec![
            step("Open the order desk", "open_site", &url, ""),
            step("Search orders", "fill_field", "Search", "today"),
            step("Read the overdue count", "read_number", "Overdue count", ""),
            step("Read the page text", "read_text", "", ""),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = LocalPageDriver::new(&["127.0.0.1"]);
    let state = run_playbook(&dir, playbook_id, None, "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "done", "the run must reach the end: {}", run.result);
    assert_eq!(run.current_step, 4);
    assert_eq!(run.current_url, url);
    assert!(run.steps.iter().all(|s| s.status == "done"));
    assert_eq!(run.steps[0].detail, format!("Opened {url}"));
    assert_eq!(run.steps[1].detail, "Filled \"Search\"");
    assert_eq!(run.steps[2].detail, "Read 12 from \"Overdue count\"", "the number comes from the served page");
    assert!(run.steps[3].detail.contains("Order desk"), "the page text comes from the served page");
    assert_eq!(driver.filled.get("search").map(|s| s.as_str()), Some("today"), "the field was really filled");
    // Every step keeps the page it ran on.
    assert!(run.steps.iter().all(|s| s.url == url), "each step keeps its page URL");
    assert!(driver.calls.contains(&"fill Search=today".to_string()));
}

/* ----------------------- 2. a click on a missing element fails by name */

#[test]
fn missing_element_click_fails_that_step_by_name() {
    let dir = new_company();
    let hand_id = setup_hand(&dir);
    let url = start_test_page();
    allow_site(&dir, "127.0.0.1").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Missing button check",
        vec![
            step("Open the order desk", "open_site", &url, ""),
            step("Click ship now", "click_button", "Ship now", ""),
            step("Read the overdue count", "read_number", "Overdue count", ""),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = LocalPageDriver::new(&["127.0.0.1"]);
    let state = run_playbook(&dir, playbook_id, None, "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "failed");
    assert_eq!(run.failed_step, "2. Click ship now");
    assert!(run.result.contains("Step 2 (Click ship now) failed"));
    assert!(run.result.contains("The button \"Ship now\" was not found on the page."));
    assert_eq!(run.steps[0].status, "done");
    assert_eq!(run.steps[1].status, "failed");
    assert_eq!(run.steps[1].url, url, "the failed step keeps the page it was on");
    assert_eq!(run.steps[2].status, "pending", "a failing step stops the run");
    assert!(!driver.calls.iter().any(|c| c.starts_with("read")));
}

/* ------------------------------- 3. a blocked host is refused */

#[test]
fn blocked_host_is_refused_and_driver_blocks_local_paths() {
    let dir = new_company();
    let hand_id = setup_hand(&dir);
    let state = create_playbook(
        &dir,
        hand_id,
        "Blocked site check",
        vec![step("Open a blocked site", "open_site", "https://blocked.example/orders", "")],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let mut driver = LocalPageDriver::new(&["127.0.0.1"]);
    let state = run_playbook(&dir, playbook_id, None, "manual", &mut driver).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "refused");
    assert_eq!(run.needs_allow_host.as_deref(), Some("blocked.example"));
    assert!(run.result.contains("not on the allowed sites list"));
    assert!(driver.calls.is_empty(), "the driver must not touch a blocked site");

    // The driver safety gate itself: only http/https, allowlisted hosts, no files.
    let allowed = vec!["allowed.example".to_string()];
    assert_eq!(
        check_navigation_url("https://allowed.example/page", &allowed).unwrap(),
        "https://allowed.example/page"
    );
    let file_err = check_navigation_url("file:///C:/Windows/win.ini", &allowed).unwrap_err();
    assert!(file_err.contains("Only http and https"), "{file_err}");
    let path_err = check_navigation_url("C:\\Users\\me\\secret.txt", &allowed).unwrap_err();
    assert!(path_err.contains("Local files"), "{path_err}");
    let ls_err = check_navigation_url("/etc/passwd", &allowed).unwrap_err();
    assert!(ls_err.contains("Local files"), "{ls_err}");
    let host_err = check_navigation_url("https://other.example/", &allowed).unwrap_err();
    assert!(host_err.contains("not on the allowed sites list"), "{host_err}");
    let driver_err = LocalPageDriver::new(&["allowed.example"])
        .open("http://127.0.0.1:9/orders")
        .unwrap_err();
    assert!(driver_err.contains("not on the allowed sites list"), "{driver_err}");
}

/* ----------------------- 4. a run past the time cap stops with a plain message */

struct SlowDriver {
    stopped: Arc<AtomicBool>,
}

impl BrowserDriver for SlowDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        Ok(url.to_string())
    }
    fn page_text(&mut self) -> Result<String, String> {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        Ok("Slow page".to_string())
    }
    fn fill(&mut self, _field: &str, _value: &str) -> Result<(), String> {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        Ok(())
    }
    fn click(&mut self, _label: &str) -> Result<(), String> {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        Ok(())
    }
    fn wait_for(&mut self, _condition: &str, _timeout_ms: u64) -> Result<(), String> {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        Ok(())
    }
    fn read_number(&mut self, _what: &str) -> Result<String, String> {
        std::thread::sleep(std::time::Duration::from_millis(1000));
        Ok("5".to_string())
    }
    fn stop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

#[test]
fn run_past_the_time_cap_stops_with_a_plain_message() {
    let dir = new_company();
    let hand_id = setup_hand(&dir);
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Slow check",
        vec![
            step("Open the page", "open_site", "https://example.com/", ""),
            step("Fill the search", "fill_field", "Search", "today"),
            step("Click go", "click_button", "Go", ""),
            step("Read the count", "read_number", "Count", ""),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let stopped = Arc::new(AtomicBool::new(false));
    let mut driver = SlowDriver { stopped: stopped.clone() };
    let control = RunControl::with_limit(1800);
    let state = run_playbook_with(&dir, playbook_id, None, "manual", &mut driver, &control).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "stopped", "the time cap stops the run");
    assert!(run.result.starts_with("Stopped at step 3 (Click go):"), "{}", run.result);
    assert!(run.result.contains("the run passed the") && run.result.contains("time limit"), "{}", run.result);
    assert_eq!(run.steps[0].status, "done");
    assert_eq!(run.steps[1].status, "done");
    assert_eq!(run.steps[2].status, "stopped");
    assert_eq!(run.steps[3].status, "pending", "no later step runs");
    assert!(stopped.load(Ordering::SeqCst), "the driver is told to stop");
    assert!(run.finished_at.is_some());
    assert!(state.audit.iter().any(|a| a.action == "run_stopped" && a.summary.contains("time limit")));
    assert!(!state.audit.iter().any(|a| a.action == "run_finished"));
}

/* ------------------------- 5. a run stops at once on Discard */

/// Sets the Discard flag while a step is running, as the Stop button does.
struct DiscardDuringClickDriver {
    cancel: Arc<AtomicBool>,
    stopped: Arc<AtomicBool>,
    calls: Vec<String>,
}

impl BrowserDriver for DiscardDuringClickDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        self.calls.push(format!("open {url}"));
        Ok(url.to_string())
    }
    fn page_text(&mut self) -> Result<String, String> {
        self.calls.push("text".to_string());
        Ok("Page".to_string())
    }
    fn fill(&mut self, field: &str, value: &str) -> Result<(), String> {
        self.calls.push(format!("fill {field}={value}"));
        Ok(())
    }
    fn click(&mut self, label: &str) -> Result<(), String> {
        self.calls.push(format!("click {label}"));
        // The owner presses Discard while this click is in flight.
        self.cancel.store(true, Ordering::SeqCst);
        Ok(())
    }
    fn wait_for(&mut self, _condition: &str, _timeout_ms: u64) -> Result<(), String> {
        self.calls.push("wait".to_string());
        Ok(())
    }
    fn read_number(&mut self, what: &str) -> Result<String, String> {
        self.calls.push(format!("read {what}"));
        Ok("1".to_string())
    }
    fn stop(&mut self) {
        self.stopped.store(true, Ordering::SeqCst);
    }
}

#[test]
fn run_stops_at_once_on_discard() {
    let dir = new_company();
    let hand_id = setup_hand(&dir);
    allow_site(&dir, "example.com").unwrap();
    let state = create_playbook(
        &dir,
        hand_id,
        "Discard check",
        vec![
            step("Open the page", "open_site", "https://example.com/", ""),
            step("Click submit", "click_button", "Submit", ""),
            step("Read the count", "read_number", "Count", ""),
            step("Read the page text", "read_text", "", ""),
        ],
    )
    .unwrap();
    let playbook_id = state.playbooks.last().unwrap().id;
    let cancel = Arc::new(AtomicBool::new(false));
    let stopped = Arc::new(AtomicBool::new(false));
    let mut driver = DiscardDuringClickDriver {
        cancel: cancel.clone(),
        stopped: stopped.clone(),
        calls: Vec::new(),
    };
    let control = RunControl {
        cancel: cancel.clone(),
        ..RunControl::default()
    };
    let state = run_playbook_with(&dir, playbook_id, None, "manual", &mut driver, &control).unwrap();
    let run = state.playbook_runs.iter().find(|r| r.playbook_id == playbook_id).unwrap();
    assert_eq!(run.status, "stopped");
    assert!(run.result.starts_with("Stopped at step 3 (Read the count):"), "{}", run.result);
    assert!(run.result.contains("you pressed Discard"), "{}", run.result);
    assert_eq!(run.steps[0].status, "done");
    assert_eq!(run.steps[1].status, "done", "the click that was in flight finished");
    assert_eq!(run.steps[2].status, "stopped");
    assert_eq!(run.steps[3].status, "pending", "nothing after the Discard runs");
    assert_eq!(driver.calls, vec!["open https://example.com/", "click Submit"]);
    assert!(stopped.load(Ordering::SeqCst), "the driver is told to stop");
    assert!(run.finished_at.is_some());
    let stops = state.audit.iter().filter(|a| a.action == "run_stopped").count();
    assert_eq!(stops, 1);
    assert!(!state.audit.iter().any(|a| a.action == "run_finished"));

    // A paused run can also be stopped directly through stop_run.
    let state = create_playbook(
        &dir,
        hand_id,
        "Pause then stop",
        vec![
            step("Open the page", "open_site", "https://example.com/", ""),
            PlaybookStep {
                ask_first: true,
                ..step("Click submit", "click_button", "Submit", "")
            },
        ],
    )
    .unwrap();
    let pause_id = state.playbooks.last().unwrap().id;
    let mut plain = LocalPageDriver::new(&["example.com"]);
    // Refuse-free run against example.com is not available offline; stop the
    // paused run at its first step by asking first.
    let first_asks = update_playbook(
        &dir,
        pause_id,
        "Pause then stop",
        vec![PlaybookStep {
            ask_first: true,
            ..step("Open the page", "open_site", "https://example.com/", "")
        }],
    )
    .unwrap();
    assert_eq!(first_asks.playbooks.iter().find(|p| p.id == pause_id).unwrap().steps.len(), 1);
    let state = run_playbook(&dir, pause_id, None, "manual", &mut plain).unwrap();
    let paused = state.playbook_runs.iter().filter(|r| r.playbook_id == pause_id).max_by_key(|r| r.id).unwrap().clone();
    assert_eq!(paused.status, "paused");
    let state = stop_run(&dir, paused.id, "Alex Rivera").unwrap();
    let stopped_run = state.playbook_runs.iter().find(|r| r.id == paused.id).unwrap();
    assert_eq!(stopped_run.status, "stopped");
    assert!(stopped_run.result.contains("you pressed Discard"));
    let card = state.approvals.iter().find(|a| a.playbook_run_id == Some(paused.id)).unwrap();
    assert_eq!(card.status, "discarded");
}
