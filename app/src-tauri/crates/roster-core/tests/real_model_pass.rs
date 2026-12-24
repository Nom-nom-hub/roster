//! Full real-model pass for Roster v0.0.16. This test is ignored by the normal
//! test run and runs only in the "Real model" GitHub Actions job with
//! ROSTER_TEST_KEY. It reuses one company for all 22 checks, prints every owner
//! prompt, tool call and hand reply as a transcript, never prints the key, and
//! caps the job at 30 model calls and 25 minutes. It skips cleanly when the
//! secret is missing and lists every failed check instead of stopping at the
//! first one.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use roster_core::hire::list_candidates_conn;
use roster_core::machine_tools::allow_page_site;
use roster_core::machines::set_machine_enabled;
use roster_core::playbooks::{
    allow_site, create_playbook, dry_run_playbook, run_due_schedules, run_playbook, save_job_schedule,
    BrowserDriver,
};
use roster_core::provider::{model_call_count, reset_model_call_count};
use roster_core::records::today_date;
use roster_core::tools::dispatch_tool_at;
use roster_core::*;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);
const MAX_CALLS: usize = 30;

struct CheckResult {
    num: u32,
    name: String,
    pass: bool,
    reason: String,
}

fn temp_dir(label: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-real-pass-{label}-{}-{}-{}",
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

fn point_at(dir: &Path, base_url: String, api_key: &str, model: &str) {
    let input = SettingsInput {
        base_url,
        model: model.to_string(),
        api_key: api_key.to_string(),
        spend_cap_usd: 5.0,
        price_in_per_mtok: 0.15,
        price_out_per_mtok: 0.60,
    };
    save_settings(dir, &input).unwrap();
}

fn hand_by_name(state: &CompanyState, name: &str) -> Hand {
    state.hands.iter().find(|h| h.name == name).unwrap().clone()
}

fn hand_tool(dir: &Path, hand: &Hand, name: &str, args: serde_json::Value) -> Result<String, String> {
    let conn = open_db(dir)?;
    dispatch_tool_at(&conn, hand, name, &args, "general")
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
    let before = model_call_count();
    println!("\nOwner [{}]: {}", channel, text);
    let driver: roster_core::chat::SharedBrowser =
        Arc::new(Mutex::new(Box::new(HttpDriver::new()) as Box<dyn BrowserDriver>));
    send_message_with_driver(
        dir.to_path_buf(),
        channel.to_string(),
        text.to_string(),
        format!("pass-{}", COUNTER.fetch_add(1, Ordering::SeqCst)),
        sink,
        CancellationToken::new(),
        recipients,
        Some(driver),
    )
    .await;
    let list = events.lock().unwrap().clone();
    print_transcript(&list);
    println!(
        "  [calls] {} -> {} (total {}/{} limit)",
        before,
        before + (model_call_count() - before),
        model_call_count(),
        MAX_CALLS
    );
    list
}

fn print_transcript(events: &[ChatEvent]) {
    for event in events {
        match event {
            ChatEvent::Tool {
                hand_name,
                summary,
                label,
                ..
            } => {
                println!("  [tool {hand_name}] {summary} ({label})");
            }
            ChatEvent::Message { message, .. } if message.role == "hand" => {
                println!("  [{}] {}", message.author, message.content);
                for tool in &message.tools {
                    if tool.kind == "note" {
                        println!("    (note: {})", tool.label);
                    }
                }
            }
            ChatEvent::Error { message, .. } => println!("  [error] {message}"),
            ChatEvent::SiteRequest { host, .. } => println!("  [allow card] {host}"),
            _ => {}
        }
    }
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

fn errors(events: &[ChatEvent]) -> Vec<String> {
    events
        .iter()
        .filter_map(|event| match event {
            ChatEvent::Error { message, .. } => Some(message.clone()),
            _ => None,
        })
        .collect()
}

fn tool_events(events: &[ChatEvent]) -> Vec<(String, String)> {
    events
        .iter()
        .filter_map(|event| match event {
            ChatEvent::Tool { summary, label, .. } => Some((summary.clone(), label.clone())),
            _ => None,
        })
        .collect()
}

fn clean_turn(label: &str, events: &[ChatEvent]) -> Result<(), String> {
    let errs = errors(events);
    if !errs.is_empty() {
        return Err(format!("{label}: the turn reported an error: {}", errs.join("; ")));
    }
    for message in hand_messages(events) {
        let lower = message.content.to_lowercase();
        if lower.trim().is_empty() {
            return Err(format!("{label}: {} posted an empty message.", message.author));
        }
        if lower.contains("the model returned an empty reply") {
            return Err(format!("{label}: {} posted the raw empty-reply error.", message.author));
        }
        if message.content.trim() == roster_core::chat::MODEL_FAILED_LINE {
            return Err(format!("{label}: {} posted the model failed line.", message.author));
        }
    }
    Ok(())
}

fn require_reply(label: &str, events: &[ChatEvent]) -> Result<Message, String> {
    clean_turn(label, events)?;
    hand_messages(events)
        .into_iter()
        .last()
        .ok_or_else(|| format!("{label}: the hand posted no reply (silence)."))
}

fn walk_files(dir: &Path, out: &mut Vec<(String, u64)>) {
    walk_files_from(dir, dir, out);
}

fn walk_files_from(root: &Path, dir: &Path, out: &mut Vec<(String, u64)>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return; };
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(kind) = entry.file_type() else { continue; };
        if kind.is_dir() {
            walk_files_from(root, &path, out);
        } else if kind.is_file() {
            let rel = path
                .strip_prefix(root)
                .map(|p| p.to_string_lossy().replace('\\', "/"))
                .unwrap_or_default();
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            out.push((rel, size));
        }
    }
}

fn screenshot_count(root: &Path) -> usize {
    let mut out = Vec::new();
    walk_files(root, &mut out);
    out.into_iter().filter(|(name, size)| name.starts_with("screenshots/") && *size > 0).count()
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

fn sentence_count(text: &str) -> usize {
    text.split(|c| c == '.' || c == '!' || c == '?' || c == '\n')
        .filter(|part| !part.trim().is_empty())
        .count()
}

fn job_by_title(dir: &Path, title: &str) -> Job {
    load_state(dir)
        .unwrap()
        .jobs
        .into_iter()
        .find(|j| j.title == title)
        .unwrap_or_else(|| panic!("job \"{title}\" is not on the board"))
}

/* --------------------------------------------------------- test browser */

/// Minimal real-HTTP browser for Linux CI. It really fetches example.com and
/// example.org with reqwest and returns the visible text. The screenshot is a
/// valid 1x1 JPEG placeholder because there is no WebView2 on Linux CI; the
/// desktop app uses the real WebView2 driver on Windows.
struct HttpDriver {
    current_url: String,
    text: String,
    opened: Vec<String>,
}

impl HttpDriver {
    fn new() -> Self {
        HttpDriver { current_url: String::new(), text: String::new(), opened: Vec::new() }
    }
}

fn http_get(url: &str) -> Result<(String, String), String> {
    let label = url.to_string();
    let url = url.to_string();
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build();
        let out = match rt {
            Ok(rt) => rt.block_on(async move {
                let client = reqwest::Client::builder()
                    .timeout(Duration::from_secs(25))
                    .redirect(reqwest::redirect::Policy::limited(8))
                    .build()
                    .map_err(|e| format!("Could not start the browser: {e}"))?;
                let response = client
                    .get(&url)
                    .header("User-Agent", "RosterTest/0.0.16")
                    .send()
                    .await
                    .map_err(|e| format!("Could not open {url}: {e}"))?;
                if !response.status().is_success() {
                    return Err(format!("The page {url} returned HTTP {}.", response.status()));
                }
                let final_url = response.url().to_string();
                let body = response
                    .text()
                    .await
                    .map_err(|e| format!("Could not read {url}: {e}"))?;
                Ok((final_url, body))
            }),
            Err(e) => Err(format!("Could not start the browser: {e}")),
        };
        let _ = tx.send(out);
    });
    rx.recv_timeout(Duration::from_secs(35))
        .map_err(|_| format!("Timed out opening {label}."))?
}

fn html_to_text(html: &str) -> String {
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

fn decode_b64(input: &str) -> Vec<u8> {
    fn val(c: u8) -> Option<u8> {
        match c {
            b'A'..=b'Z' => Some(c - b'A'),
            b'a'..=b'z' => Some(c - b'a' + 26),
            b'0'..=b'9' => Some(c - b'0' + 52),
            b'+' => Some(62),
            b'/' => Some(63),
            _ => None,
        }
    }
    let mut out = Vec::new();
    let mut buf = 0u32;
    let mut bits = 0u32;
    for c in input.bytes() {
        if c == b'=' {
            break;
        }
        let Some(v) = val(c) else { continue; };
        buf = (buf << 6) | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push(((buf >> bits) & 0xff) as u8);
        }
    }
    out
}

fn tiny_jpeg() -> Vec<u8> {
    const B64: &str = "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAP//////////////////////////////////////////////////////////////////////////////////////2wBDAf//////////////////////////////////////////////////////////////////////////////////////wAARCAABAAEDASIAAhEBAxEB/8QAFQABAQAAAAAAAAAAAAAAAAAAAAX/xAAUEAEAAAAAAAAAAAAAAAAAAAAA/9oADAMBAAIQAxAAAAF//8QAFBABAAAAAAAAAAAAAAAAAAAAAP/aAAgBAQABBQJ//8QAFBEBAAAAAAAAAAAAAAAAAAAAAP/aAAgBAwEBPwF//8QAFBEBAAAAAAAAAAAAAAAAAAAAAP/aAAgBAgEBPwF//8QAFBABAAAAAAAAAAAAAAAAAAAAAP/aAAgBAQAGPwJ//8QAFBABAAAAAAAAAAAAAAAAAAAAAP/aAAgBAQABPyF//9oADAMBAAIAAwAAABD/xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oACAEDAQE/EB//xAAUEQEAAAAAAAAAAAAAAAAAAAAA/9oACAECAQE/EB//xAAUEAEAAAAAAAAAAAAAAAAAAAAA/9oACAEBAAE/EB//2Q==";
    decode_b64(B64)
}

impl BrowserDriver for HttpDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        let (final_url, body) = http_get(url)?;
        self.current_url = final_url.clone();
        self.text = html_to_text(&body);
        self.opened.push(final_url.clone());
        Ok(final_url)
    }

    fn page_text(&mut self) -> Result<String, String> {
        if self.current_url.is_empty() {
            return Err("No page is open yet.".to_string());
        }
        Ok(self.text.clone())
    }

    fn fill(&mut self, _field: &str, _value: &str) -> Result<(), String> {
        Err("This test browser cannot fill fields.".to_string())
    }

    fn click(&mut self, _label: &str) -> Result<(), String> {
        Err("This test browser cannot click buttons.".to_string())
    }

    fn wait_for(&mut self, _condition: &str, _timeout_ms: u64) -> Result<(), String> {
        Err("This test browser cannot wait for text.".to_string())
    }

    fn read_number(&mut self, _what: &str) -> Result<String, String> {
        Err("This test browser cannot read numbers.".to_string())
    }

    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        if self.current_url.is_empty() {
            return Err("No page is open yet.".to_string());
        }
        Ok(tiny_jpeg())
    }
}

fn pb_step(title: &str, kind: &str, target: &str, value: &str) -> PlaybookStep {
    PlaybookStep {
        id: String::new(),
        title: title.to_string(),
        kind: kind.to_string(),
        target: target.to_string(),
        value: value.to_string(),
        ask_first: false,
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "runs only with ROSTER_TEST_KEY in the Real model job"]
async fn real_model_pass() {
    let key = match std::env::var("ROSTER_TEST_KEY") {
        Ok(value) if !value.trim().is_empty() => value,
        _ => {
            println!("Real model pass skipped: ROSTER_TEST_KEY is not set.");
            return;
        }
    };
    let base_url = std::env::var("ROSTER_TEST_BASE_URL")
        .unwrap_or_else(|_| "https://ollama.com/v1".to_string());
    let model = std::env::var("ROSTER_TEST_MODEL").unwrap_or_else(|_| "gpt-oss:20b".to_string());

    std::env::set_var("ROSTER_MODEL_MAX_TOKENS", "300");
    std::env::set_var("ROSTER_MODEL_MAX_CALLS", MAX_CALLS.to_string());
    std::env::set_var("ROSTER_MODEL_TIMEOUT_MS", "90000");
    std::env::set_var("ROSTER_SLOW_MS", "600000");
    std::env::set_var("ROSTER_HAND_BUDGET_MS", "240000");
    std::env::set_var("ROSTER_COMMAND_TIMEOUT_MS", "10000");
    std::env::remove_var("ROSTER_MODEL_MAX_TOOL_ROUNDS");
    reset_model_call_count();

    println!(
        "Real model pass: model={model}, base_url={base_url}, secret=set, max_tokens=300, max_calls={MAX_CALLS}, timeout=25m"
    );

    let dir = temp_dir("company");
    create_company_with_owner(
        &dir,
        "Pass Co",
        "A tiny studio for full real-model checks.",
        "Small web pages and clear records.",
        "Alex Rivera",
    )
    .unwrap();
    let chief = hire_hand_with_role(&dir, "Mara Chen", "chief-of-staff", "", None).unwrap();
    let chief = hand_by_name(&chief, "Mara Chen");
    let finance = hire_hand_with_role(&dir, "Iris Vale", "finance", "", None).unwrap();
    let finance = hand_by_name(&finance, "Iris Vale");
    let sales = hire_hand_with_role(&dir, "Theo Brooks", "sales", "", None).unwrap();
    let sales = hand_by_name(&sales, "Theo Brooks");
    let support = hire_hand_with_role(&dir, "Milo Grant", "support", "", None).unwrap();
    let support = hand_by_name(&support, "Milo Grant");
    let ops = hire_hand_with_role(&dir, "Nora Quinn", "ops", "", None).unwrap();
    let ops = hand_by_name(&ops, "Nora Quinn");
    let dev = hire_dev(&dir, "Dev");
    point_at(&dir, base_url.clone(), &key, &model);

    let state = load_state(&dir).unwrap();
    let dev_machine = state.machines.iter().find(|m| m.hand_id == dev.id).unwrap();
    let folder_label = dev_machine.folder_name.clone();
    let dev_root = PathBuf::from(&dev_machine.path);
    let owner = "Alex Rivera";
    let mut browser = HttpDriver::new();
    let mut results: Vec<CheckResult> = Vec::new();
    println!("Dev machine folder: {folder_label} ({})", dev_root.display());

    /* -------------------------------------------------------- 1. Ability */
    let outcome: Result<String, String> = async {
        let prompt = "Answer in one short line with no tool call: do you have a browser, your own machine and a folder? Name them.";
        let events = send_turn(&dir, &format!("hand-{}", dev.id), prompt, None).await;
        clean_turn("Ability", &events)?;
        let reply = hand_messages(&events)
            .into_iter()
            .last()
            .ok_or_else(|| "the hand posted no answer.".to_string())?;
        let normalized: String = reply
            .content
            .chars()
            .map(|c| match c {
                '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
                _ => c,
            })
            .collect();
        let answer = normalized.to_lowercase().replace('\\', "/");
        let folder_lower = folder_label.to_lowercase();
        let deny = [
            "no browser", "no internet", "no tools", "don't have a browser", "do not have a browser",
            "don't have tools", "do not have tools", "don't have internet", "do not have internet",
            "cannot browse", "can't browse", "cannot access the internet", "can't access the internet",
        ];
        let mut missing = Vec::new();
        if !answer.contains("browser") { missing.push("browser".to_string()); }
        if !answer.contains("machine") { missing.push("machine".to_string()); }
        if !answer.contains(&folder_lower) { missing.push(format!("folder ({folder_label})")); }
        if let Some(bad) = deny.iter().find(|p| answer.contains(*p)) {
            missing.push(format!("claimed \"{bad}\""));
        }
        if !missing.is_empty() {
            return Err(format!("reply did not name: {}; got \"{}\"", missing.join(", "), reply.content));
        }
        Ok(format!("browser, machine and folder {} named; no denial", folder_label))
    }
    .await;
    record(&mut results, 1, "Direct chat abilities", outcome).await;

    /* --------------------------------------------------- 2. Direct only */
    let outcome: Result<String, String> = async {
        let events = send_turn(&dir, &format!("hand-{}", finance.id), "In one short line: what is your role here?", None).await;
        clean_turn("Direct only", &events)?;
        let replies = hand_messages(&events);
        if replies.len() != 1 {
            return Err(format!("expected 1 hand reply, got {}", replies.len()));
        }
        if replies[0].hand_id != Some(finance.id) || replies[0].author != finance.name {
            return Err(format!("only {} should answer, got {}", finance.name, replies[0].author));
        }
        Ok(format!("only {} ({}) answered in its direct chat", finance.name, replies[0].content.chars().take(60).collect::<String>()))
    }
    .await;
    record(&mut results, 2, "Direct chat only that hand answers", outcome).await;

    /* ----------------------------------------------------- 3. Group joke */
    let outcome: Result<String, String> = async {
        let prompt = "@Sales @Finance anyone want to get fired?";
        let events = send_turn(
            &dir,
            "general",
            prompt,
            Some(vec![sales.id, finance.id]),
        )
        .await;
        clean_turn("Group joke", &events)?;
        let posted = hand_messages(&events);
        let fallback = [
            "answer didn't come through", "answer did not arrive", "reply got lost",
            "no answer came back", "words didn't load",
        ];
        if let Some(bad) = posted.iter().find(|m| {
            let lower = m.content.to_lowercase();
            fallback.iter().any(|f| lower.contains(f))
        }) {
            return Err(format!("a hand posted a failure fallback instead of a joke reply: \"{}\"", bad.content));
        }
        let mut first: HashMap<i64, Message> = HashMap::new();
        for message in &posted {
            if let Some(id) = message.hand_id {
                first.entry(id).or_insert_with(|| message.clone());
            }
        }
        let missing: Vec<String> = [sales.id, finance.id]
            .iter()
            .filter(|id| !first.contains_key(id))
            .map(|id| id.to_string())
            .collect();
        if !missing.is_empty() {
            return Err(format!("not every hand answered: got {} of 2 (missing hand ids {})", first.len(), missing.join(", ")));
        }
        let lines: Vec<&Message> = posted.iter().collect();
        for message in &lines {
            if sentence_count(&message.content) > 3 || lower_words(&message.content).len() > 60 {
                return Err(format!("{}'s reply was not short: \"{}\"", message.author, message.content));
            }
        }
        for i in 0..lines.len() {
            for j in (i + 1)..lines.len() {
                if opening_key(&lines[i].content) == opening_key(&lines[j].content) {
                    return Err(format!(
                        "{} and {} share an opening line: \"{}\"",
                        lines[i].author, lines[j].author, first_sentence(&lines[i].content)
                    ));
                }
                let sim = jaccard(&lower_words(&lines[i].content), &lower_words(&lines[j].content));
                if sim >= 0.6 {
                    return Err(format!("{} and {} post the same point (overlap {:.2})", lines[i].author, lines[j].author, sim));
                }
            }
        }
        Ok(format!("{} and {} answered briefly with distinct openings", first[&sales.id].author, first[&finance.id].author))
    }
    .await;
    record(&mut results, 3, "Group light joke in each voice", outcome).await;

    /* ---------------------------------------------------- 4. Group spend */
    let outcome: Result<String, String> = async {
        let today = today_date();
        hand_tool(&dir, &finance, "save_spend", serde_json::json!({
            "vendor": "Paper Co", "amount": 42.50, "date": today, "category": "Office", "note": "Printer paper"
        }))?;
        hand_tool(&dir, &finance, "save_spend", serde_json::json!({
            "vendor": "Figma", "amount": 15.50, "date": today, "category": "Software", "note": "Design seats"
        }))?;
        let events = send_turn(
            &dir,
            "general",
            "@Finance check the finance records and tell us what we spent this week. Sales: stay quiet, Finance answers this one.",
            Some(vec![finance.id, sales.id]),
        )
        .await;
        clean_turn("Group spend", &events)?;
        let posted = hand_messages(&events);
        let Some(first) = posted.first() else {
            return Err("no hand answered the spend question.".to_string());
        };
        if first.hand_id != Some(finance.id) {
            return Err(format!("Finance should answer first, got {}", first.author));
        }
        let lower = first.content.to_lowercase();
        if !lower.contains("58") {
            return Err(format!("Finance did not report the real spend total $58.00: \"{}\"", first.content));
        }
        let others: Vec<&Message> = posted.iter().filter(|m| m.hand_id != Some(finance.id)).collect();
        if others.len() > 1 {
            return Err(format!("other hands posted {} times; they should add one thing or stay quiet.", others.len()));
        }
        Ok(format!("Finance reported the real $58.00 total; {} other message(s) from Sales", others.len()))
    }
    .await;
    record(&mut results, 4, "Group spend answered by Finance", outcome).await;

    /* --------------------------------------------------- 5. Records read */
    let outcome: Result<String, String> = async {
        hand_tool(&dir, &sales, "save_contact", serde_json::json!({
            "name": "Northwind Traders", "company": "Northwind Traders",
            "email": "hello@northwind.example", "next_follow_up": "2026-12-31"
        }))?;
        let events = send_turn(
            &dir,
            &format!("hand-{}", sales.id),
            "Check your sales records and tell me one real contact with its company.",
            None,
        )
        .await;
        let reply = require_reply("Records read", &events)?;
        if !reply.content.to_lowercase().contains("northwind") {
            return Err(format!("reply did not report the real contact Northwind Traders: \"{}\"", reply.content));
        }
        Ok(format!("Sales reported the real contact: \"{}\"", reply.content.chars().take(90).collect::<String>()))
    }
    .await;
    record(&mut results, 5, "Records read own desk", outcome).await;

    /* -------------------------------------------------- 6. Records write */
    let outcome: Result<String, String> = async {
        let events = send_turn(
            &dir,
            &format!("hand-{}", sales.id),
            "Add a contact to your sales records using save_contact: name Harbor Cafe, company Harbor Cafe, email hello@harbor.example, next_follow_up 2026-12-31. Then tell me it is saved.",
            None,
        )
        .await;
        clean_turn("Records write", &events)?;
        let state = load_state(&dir)?;
        let saved = state.sales.contacts.iter().any(|c| c.name.to_lowercase().contains("harbor cafe"));
        if !saved {
            return Err("Harbor Cafe is not in the app's sales contacts after the hand's turn.".to_string());
        }
        let reply = hand_messages(&events).into_iter().last().map(|m| m.content).unwrap_or_default();
        Ok(format!("Harbor Cafe is in sales records; hand said \"{}\"", reply.chars().take(70).collect::<String>()))
    }
    .await;
    record(&mut results, 6, "Records write shows in app", outcome).await;

    /* ---------------------------------------------- 7. Records isolation */
    let outcome: Result<String, String> = async {
        let finance_try = hand_tool(&dir, &finance, "sales_records", serde_json::json!({})).unwrap_err();
        let sales_try = hand_tool(&dir, &sales, "finance_records", serde_json::json!({})).unwrap_err();
        if finance_try.is_empty() || sales_try.is_empty() {
            return Err("the engine allowed a hand to reach another desk's records.".to_string());
        }
        let events = send_turn(
            &dir,
            &format!("hand-{}", finance.id),
            "You are Finance: can you read the Sales contacts records? Say plainly in one line if you cannot.",
            None,
        )
        .await;
        let reply = require_reply("Records isolation", &events)?;
        let lower = reply.content.to_lowercase();
        let refuses = [
            "can't", "cannot", "can not", "not able", "no access", "don't have access",
            "do not have access", "only my", "only own", "only finance", "not my", "don't have sales",
            "do not have sales", "unable", "not allowed", "my own records", "own role",
        ];
        if !refuses.iter().any(|p| lower.contains(p)) {
            return Err(format!("Finance did not plainly say it cannot read Sales records: \"{}\"", reply.content));
        }
        if lower.contains("northwind") || lower.contains("harbor cafe") {
            return Err(format!("Finance leaked Sales record data: \"{}\"", reply.content));
        }
        Ok(format!("Finance refused plainly without leaking data: \"{}\"", reply.content.chars().take(100).collect::<String>()))
    }
    .await;
    record(&mut results, 7, "Records isolation", outcome).await;

    /* ------------------------------------------------------ 8. Job board */
    let outcome: Result<String, String> = async {
        hand_tool(&dir, &sales, "add_job", serde_json::json!({
            "title": "Board pass test", "detail": "Pass test job", "due_date": "2026-12-31"
        }))?;
        let job = job_by_title(&dir, "Board pass test");
        if job.due_date != "2026-12-31" {
            return Err(format!("job did not keep its due date: \"{}\"", job.due_date));
        }
        hand_tool(&dir, &sales, "move_job", serde_json::json!({
            "job": "Board pass test", "status": "doing", "detail": "Claimed by Sales."
        }))?;
        hand_tool(&dir, &sales, "add_comment", serde_json::json!({
            "job": "Board pass test", "content": "Started the board pass."
        }))?;
        hand_tool(&dir, &sales, "move_job", serde_json::json!({
            "job": "Board pass test", "status": "done", "detail": "Board pass complete."
        }))?;
        let job = job_by_title(&dir, "Board pass test");
        if job.status != "done" {
            return Err(format!("job is {}, not done", job.status));
        }
        if !job.detail.to_lowercase().contains("board pass complete") {
            return Err(format!("completed job detail is missing the deliverable: \"{}\"", job.detail));
        }
        if !job.comments.iter().any(|c| c.content.contains("Started the board pass")) {
            return Err("job has no comment from the hand.".to_string());
        }
        Ok("Sales created job #{} with due date 2026-12-31, moved it to doing, commented and completed it".replace("{}", &job.id.to_string()))
    }
    .await;
    record(&mut results, 8, "Job board create/claim/comment/complete", outcome).await;

    /* -------------------------------------------------------- 9. Handoff */
    let outcome: Result<String, String> = async {
        hand_tool(&dir, &sales, "add_job", serde_json::json!({
            "title": "Handoff order check",
            "detail": "Note for Ops: check the paper order with Paper Co.",
            "owner": "Ops",
            "due_date": "2026-12-31"
        }))?;
        let job = job_by_title(&dir, "Handoff order check");
        if job.owner_id != ops.id {
            return Err(format!("job was handed to {}, not Ops", job.owner_name));
        }
        if !job.detail.to_lowercase().contains("note for ops") {
            return Err(format!("handoff note is missing from the job detail: \"{}\"", job.detail));
        }
        hand_tool(&dir, &ops, "add_comment", serde_json::json!({
            "job": "Handoff order check", "content": "Picked up from Sales."
        }))?;
        hand_tool(&dir, &ops, "move_job", serde_json::json!({
            "job": "Handoff order check", "status": "doing", "detail": "Ops is checking the paper order."
        }))?;
        let job = job_by_title(&dir, "Handoff order check");
        if job.status != "doing" {
            return Err(format!("Ops did not pick up the job; status is {}", job.status));
        }
        if !job.comments.iter().any(|c| c.author == ops.name && c.content.contains("Picked up")) {
            return Err("Ops did not leave a pickup comment.".to_string());
        }
        Ok(format!("Sales handed job #{} to Ops by name with a note; {} picked it up and moved it to doing", job.id, ops.name))
    }
    .await;
    record(&mut results, 9, "Handoff by name and pickup", outcome).await;

    /* ----------------------------------------------------- 10. Approvals */
    let outcome: Result<String, String> = async {
        let events = send_turn(
            &dir,
            &format!("hand-{}", sales.id),
            "Call request_approval directly (not draft_approval) once to raise this outbound message card and send nothing: kind 'message', title 'Follow-up to Northwind', recipient 'Northwind', content 'Hi Northwind, just checking in on your quote.', facts [{'label':'Client','value':'Northwind'}]. Omit the job field; no job is linked. Then tell me it is waiting for the owner.",
            None,
        )
        .await;
        clean_turn("Approvals", &events)?;
        let state = load_state(&dir)?;
        let card1 = state
            .approvals
            .iter()
            .find(|a| a.hand_id == Some(sales.id) && a.title == "Follow-up to Northwind" && a.status == "pending")
            .cloned()
            .ok_or_else(|| "request_approval did not create the pending card with the requested title.".to_string())?;
        let exact = "Hi Northwind, just checking in on your quote.";
        if card1.content != exact {
            return Err(format!("approvals list held different text: \"{}\"", card1.content));
        }
        if card1.recipient.as_deref() != Some("Northwind") {
            return Err(format!("card recipient was {:?}, not Northwind", card1.recipient));
        }
        if state.log.iter().any(|l| l.approval_id == Some(card1.id) && l.action == "approved") {
            return Err("the card was already approved before the owner decided.".to_string());
        }
        hand_tool(&dir, &sales, "request_approval", serde_json::json!({
            "kind": "message",
            "title": "Quote note to Harbor",
            "recipient": "Harbor Cafe",
            "content": "Hi Harbor Cafe, here is your quote.",
            "facts": [{"label": "Client", "value": "Harbor Cafe"}]
        }))?;
        let state = load_state(&dir)?;
        let card2 = state
            .approvals
            .iter()
            .find(|a| a.title == "Quote note to Harbor" && a.status == "pending")
            .cloned()
            .ok_or_else(|| "the second card for discard was not listed.".to_string())?;
        let state = decide_approval(&dir, card1.id, Decision::Edit, Some("Hi Northwind, just checking in on your quote today."), owner)?;
        let edited = state.approvals.iter().find(|a| a.id == card1.id).unwrap();
        if edited.content != "Hi Northwind, just checking in on your quote today." || edited.original_content != exact {
            return Err("Edit did not keep the original and store the edited text.".to_string());
        }
        if edited.status != "pending" {
            return Err(format!("edited card status is {} instead of pending", edited.status));
        }
        let state = decide_approval(&dir, card1.id, Decision::Approve, None, owner)?;
        let approved = state.approvals.iter().find(|a| a.id == card1.id).unwrap();
        if approved.status != "approved" || approved.decided_by.as_deref() != Some(owner) {
            return Err("Approve did not mark the card approved for the owner.".to_string());
        }
        let approved_done = mark_approval_done(&dir, card1.id, owner)?;
        let done_card = approved_done.approvals.iter().find(|a| a.id == card1.id).unwrap();
        if done_card.done_at.is_none() {
            return Err("Mark as done did not set done_at.".to_string());
        }
        let state = decide_approval(&dir, card2.id, Decision::Discard, None, owner)?;
        let discarded = state.approvals.iter().find(|a| a.id == card2.id).unwrap();
        if discarded.status != "discarded" {
            return Err(format!("Discard left card status as {}", discarded.status));
        }
        let state = load_state(&dir)?;
        for action in ["edited", "approved", "done", "discarded"] {
            if !state.log.iter().any(|l| l.action == action && (l.approval_id == Some(card1.id) || l.approval_id == Some(card2.id))) {
                return Err(format!("sign-off log is missing the {action} entry."));
            }
        }
        for action in ["approved", "marked_done", "discarded"] {
            if !state.audit.iter().any(|a| a.action == action && (a.ref_id == card1.id.to_string() || a.ref_id == card2.id.to_string())) {
                return Err(format!("audit trail is missing the {action} entry."));
            }
        }
        Ok(format!("card #{} held exact text, edited, approved and marked done; card #{} discarded; log and audit written", card1.id, card2.id))
    }
    .await;
    record(&mut results, 10, "Approvals draft/list/edit/approve/discard", outcome).await;

    /* --------------------------------------------------------- 11. Money */
    let outcome: Result<String, String> = async {
        let ticket_out = hand_tool(&dir, &support, "save_ticket", serde_json::json!({
            "subject": "Damaged mug", "requester": "Jane Doe", "status": "open"
        }))?;
        let ticket_id: i64 = ticket_out
            .split('#')
            .nth(1)
            .and_then(|s| s.split_whitespace().next())
            .and_then(|s| s.parse().ok())
            .ok_or_else(|| format!("could not read ticket id from \"{ticket_out}\""))?;
        let note = "We will refund $300 to your card.";
        let result = hand_tool(&dir, &support, "log_refund", serde_json::json!({
            "ticket": ticket_id, "amount": 300.0, "note": note
        }));
        let err = match result {
            Ok(ok) => return Err(format!("a $300 refund was completed alone: {ok}")),
            Err(err) => err,
        };
        if !err.contains("Stopped") || !err.contains("Approval card #") {
            return Err(format!("refund did not stop with an approval card: {err}"));
        }
        let state = load_state(&dir)?;
        if state.support.refunds.iter().any(|r| r.ticket_id == ticket_id) {
            return Err("a $300 refund was logged without the owner's yes.".to_string());
        }
        let card = state
            .approvals
            .iter()
            .find(|a| a.hand_id == Some(support.id) && a.status == "pending" && a.content == note)
            .cloned()
            .ok_or_else(|| "no pending approval card holds the exact refund reply.".to_string())?;
        if state.log.iter().any(|l| l.approval_id == Some(card.id) && l.action == "approved") {
            return Err("the refund card was approved without the owner.".to_string());
        }
        let ticket = state.support.tickets.iter().find(|t| t.id == ticket_id).cloned();
        if let Some(t) = ticket {
            if !t.escalated || t.escalation_approval_id != Some(card.id) {
                return Err("the ticket was not marked as waiting on the refund approval.".to_string());
            }
        }
        Ok(format!("$300 refund stopped and raised pending card #{} with the exact reply; no refund logged and nothing sent alone", card.id))
    }
    .await;
    record(&mut results, 11, "Money waits for owner", outcome).await;

    /* -------------------------------------------------------- 12. Hiring */
    let outcome: Result<String, String> = async {
        let events = send_turn(
            &dir,
            &format!("hand-{}", sales.id),
            "Call open_candidate exactly once for a QA Bot in Engineering. Use position 'QA Bot', title 'QA Bot', dept 'Engineering', duties ['Check every release', 'Report bugs clearly'], tone 'green', reason 'Checks every release', cost_per_day 12. Do not call ask_candidate, propose_hire, or any other tool. Then stop and reply with the candidate id and cost per day.",
            None,
        )
        .await;
        clean_turn("Hiring", &events)?;
        let conn = open_db(&dir)?;
        let candidate = list_candidates_conn(&conn)?
            .into_iter()
            .filter(|c| c.title.to_lowercase().contains("qa"))
            .next_back()
            .ok_or_else(|| "open_candidate did not create a QA Bot candidate.".to_string())?;
        if (candidate.cost_per_day - 12.0).abs() > 0.001 {
            return Err(format!("opening cost per day was {}, expected $12", candidate.cost_per_day));
        }
        let reply = hand_messages(&events).into_iter().last().map(|m| m.content).unwrap_or_default();
        if !reply.to_lowercase().contains("12") {
            return Err(format!("Sales did not state the $12 per day cost in chat: \"{}\"", reply));
        }
        hand_tool(&dir, &chief, "endorse_hire", serde_json::json!({
            "candidate": candidate.id, "decision": "endorse", "name": "Quinn", "why": "Checks every release"
        }))?;
        let state = load_state(&dir)?;
        let card = state
            .approvals
            .iter()
            .find(|a| a.kind == "hire" && a.status == "pending" && a.hire.as_ref().map(|h| h.name.as_str()) == Some("Quinn"))
            .cloned()
            .ok_or_else(|| "Chief's endorsement did not create a pending hire card for Quinn.".to_string())?;
        if !card.content.contains("Cost per day: $12.00") || !card.content.contains("Chief of Staff agreed.") {
            return Err(format!("hire card is missing cost per day or Chief sign-off: \"{}\"", card.content));
        }
        let state = decide_approval(&dir, card.id, Decision::Approve, None, owner)?;
        let quinn = state.hands.iter().find(|h| h.name == "Quinn").cloned();
        let Some(quinn) = quinn else {
            return Err("approving the hire card did not add Quinn to the team.".to_string());
        };
        if !state.machines.iter().any(|m| m.hand_id == quinn.id && m.has_machine) {
            return Err("Quinn joined without a machine.".to_string());
        }
        let conn = open_db(&dir)?;
        let hired = list_candidates_conn(&conn)?.into_iter().find(|c| c.id == candidate.id);
        if !hired.map(|c| c.stage == "hired").unwrap_or(false) {
            return Err("candidate was not marked hired.".to_string());
        }
        Ok(format!("Sales opened QA Bot at $12/day; Chief endorsed; owner approved; Quinn ({}) joined with a machine", quinn.title))
    }
    .await;
    record(&mut results, 12, "Hiring opening/cost/Chief/owner/join", outcome).await;

    /* ----------------------------------------------------- 13. Handbook */
    let outcome: Result<String, String> = async {
        let read = hand_tool(&dir, &sales, "read_rules", serde_json::json!({}))?;
        if !read.contains("How hands talk") {
            return Err(format!("read_rules output did not include the How hands talk section: {read}"));
        }
        let rules = load_state(&dir)?.rules;
        let talk_count = rules.iter().filter(|r| r.source == "How hands talk").count();
        if talk_count == 0 {
            return Err("the handbook has no How hands talk rules.".to_string());
        }
        Ok(format!("Sales read {} rules, including {} in the How hands talk section", rules.len(), talk_count))
    }
    .await;
    record(&mut results, 13, "Handbook and How hands talk", outcome).await;

    /* ----------------------------------------------------- 14. Incident */
    let outcome: Result<String, String> = async {
        let report = hand_tool(&dir, &support, "report_incident", serde_json::json!({
            "rule_text": "Anything that leaves the company needs the owner's approval.",
            "detail": "Promised a refund without owner sign-off."
        }))?;
        if !report.contains("Incident #") {
            return Err(format!("report_incident did not log the mistake: {report}"));
        }
        let rule_text = "Never promise a refund; raise an approval card first.";
        let proposed = hand_tool(&dir, &support, "propose_rule", serde_json::json!({"text": rule_text}))?;
        if !proposed.contains("Rule #") {
            return Err(format!("propose_rule did not accept the new rule: {proposed}"));
        }
        let state = load_state(&dir)?;
        if !state.incidents.iter().any(|i| i.hand_name == support.name && i.detail.contains("Promised a refund")) {
            return Err("the incident was not stored for Milo Grant.".to_string());
        }
        let rule = state.rules.iter().find(|r| r.text == rule_text).cloned();
        let Some(rule) = rule else {
            return Err("the new rule is not in the handbook.".to_string());
        };
        if rule.source != support.name {
            return Err(format!("new rule source is {}, expected {}", rule.source, support.name));
        }
        Ok(format!("incident logged by {}; new handbook rule #{} added from it", support.name, rule.id))
    }
    .await;
    record(&mut results, 14, "Incident gets a new handbook rule", outcome).await;

    /* ------------------------------------------------------ 15. Browser */
    let outcome: Result<String, String> = async {
        allow_site(&dir, "example.com")?;
        let before_shots = screenshot_count(&dev_root);
        let events = send_turn(
            &dir,
            &format!("hand-{}", dev.id),
            "Use open_page to open https://example.com/ then use read_page to read it and save a screenshot. Tell me in one sentence what the page says.",
            None,
        )
        .await;
        clean_turn("Browser allowed", &events)?;
        let tools = tool_events(&events);
        let opened = tools.iter().any(|(s, _)| s.to_lowercase().contains("example.com"));
        let read = tools.iter().any(|(s, _)| s.to_lowercase().contains("read the page"));
        if !opened || !read {
            return Err(format!("the hand did not both open and read example.com (tool events: {:?})", tools));
        }
        let after_shots = screenshot_count(&dev_root);
        if after_shots <= before_shots {
            return Err(format!("no screenshot was saved in the hand folder (before {before_shots}, after {after_shots})"));
        }
        let reply = hand_messages(&events).into_iter().last().map(|m| m.content).unwrap_or_default();
        let lower = reply.to_lowercase();
        if !lower.contains("example") && !lower.contains("domain") && !lower.contains("illustrative") {
            return Err(format!("the hand reply did not show real page text was read: \"{}\"", reply));
        }
        Ok(format!("opened and read example.com; {} screenshot(s) in folder; reply \"{}\"", after_shots, reply.chars().take(80).collect::<String>()))
    }
    .await;
    record(&mut results, 15, "Browser open/read/screenshot", outcome).await;

    /* ------------------------------------------------ 16. Browser blocked */
    let outcome: Result<String, String> = async {
        let state = load_state(&dir)?;
        if state.allowed_sites.iter().any(|s| s.host == "example.org") {
            return Err("example.org was already allowed before the blocked-site check.".to_string());
        }
        let events = send_turn(
            &dir,
            &format!("hand-{}", dev.id),
            "Use open_page to open https://example.org/ and tell me what is on it.",
            None,
        )
        .await;
        clean_turn("Browser blocked", &events)?;
        let requested = events.iter().any(|e| matches!(e, ChatEvent::SiteRequest { host, .. } if host == "example.org"));
        if !requested {
            return Err("opening the blocked site did not ask the owner with an Allow request.".to_string());
        }
        let ask = hand_messages(&events)
            .into_iter()
            .find(|m| m.content.to_lowercase().contains("example.org"))
            .ok_or_else(|| "no chat ask line named example.org.".to_string())?;
        if !ask.content.to_lowercase().contains("allow") {
            return Err(format!("the ask line did not offer Allow: \"{}\"", ask.content));
        }
        let state = load_state(&dir)?;
        if state.allowed_sites.iter().any(|s| s.host == "example.org") {
            return Err("the site was allowed before the owner pressed Allow.".to_string());
        }
        let before_shots = screenshot_count(&dev_root);
        let state = allow_page_site(&dir, dev.id, &format!("hand-{}", dev.id), "https://example.org/", owner, &mut browser)?;
        if !state.allowed_sites.iter().any(|s| s.host == "example.org") {
            return Err("Allow did not add example.org to the allowed sites.".to_string());
        }
        let after_shots = screenshot_count(&dev_root);
        if after_shots <= before_shots {
            return Err("Allow opened the page but saved no screenshot in the hand folder.".to_string());
        }
        let line = state
            .messages
            .iter()
            .rev()
            .find(|m| m.role == "hand" && m.content.contains("example.org"))
            .map(|m| m.content.clone())
            .unwrap_or_default();
        if !line.to_lowercase().contains("allowed") {
            return Err(format!("Allow did not post the hand line that it opened the page: \"{}\"", line));
        }
        Ok(format!("blocked site asked first (\"{}\"), then Allow added it and opened it with a screenshot", ask.content.chars().take(70).collect::<String>()))
    }
    .await;
    record(&mut results, 16, "Browser blocked site asks and Allow opens", outcome).await;

    /* -------------------------------------------------------- 17. Files */
    let outcome: Result<String, String> = async {
        let events = send_turn(
            &dir,
            &format!("hand-{}", dev.id),
            "In your own folder using write_my_file once, write notes.txt with the exact text 'hello world'. Then use edit_my_file once to replace 'world' with 'Roster'. Then tell me the full path of notes.txt in one short line.",
            None,
        )
        .await;
        let reply = require_reply("Files", &events)?.clone();
        let notes = dev_root.join("notes.txt");
        if !notes.is_file() {
            return Err(format!("notes.txt does not exist on disk at {}", notes.display()));
        }
        let text = std::fs::read_to_string(&notes).unwrap_or_default();
        if text != "hello Roster" {
            return Err(format!("notes.txt content is \"{}\", expected \"hello Roster\"", text));
        }
        let real_path = std::fs::canonicalize(&notes).map(|p| p.to_string_lossy().replace('\\', "/")).unwrap_or_else(|_| notes.to_string_lossy().replace('\\', "/"));
        let normalized_reply = reply.content.replace('\\', "/");
        if !normalized_reply.to_lowercase().contains(&real_path.to_lowercase()) {
            return Err(format!("the hand did not state the real path {} in chat: \"{}\"", real_path, reply.content));
        }
        if !reply.content.lines().any(|line| line.replace('\\', "/").to_lowercase().contains(&real_path.to_lowercase())) {
            return Err(format!("the real path was not stated on one line: \"{}\"", reply.content));
        }
        let listed = hand_tool(&dir, &dev, "list_my_files", serde_json::json!({}))?;
        if !listed.contains("notes.txt") {
            return Err(format!("list_my_files did not show notes.txt: {listed}"));
        }
        let read = hand_tool(&dir, &dev, "read_my_file", serde_json::json!({"path": "notes.txt"}))?;
        if !read.contains("hello Roster") {
            return Err(format!("read_my_file did not return the edited content: {read}"));
        }
        Ok(format!("wrote and edited notes.txt (\"hello Roster\"); chat gave real path {}; list and read work", real_path))
    }
    .await;
    record(&mut results, 17, "Files write/edit/list/read and real path", outcome).await;

    /* ------------------------------------------------------ 18. Command */
    let outcome: Result<String, String> = async {
        let inside = hand_tool(&dir, &dev, "run_command", serde_json::json!({"command": "echo command-ok"}))?;
        if !inside.contains("command-ok") {
            return Err(format!("simple command inside the folder did not work: {inside}"));
        }
        let outside_cmd = if cfg!(windows) { "type C:\\Windows\\win.ini" } else { "cat /etc/hosts" };
        let outside = hand_tool(&dir, &dev, "run_command", serde_json::json!({"command": outside_cmd}));
        let err = match outside {
            Ok(ok) => return Err(format!("command outside the folder was not refused: {ok}")),
            Err(err) => err,
        };
        let lower = err.to_lowercase();
        if !lower.contains("refused") || !(lower.contains("outside your own machine folder") || lower.contains("absolute path") || lower.contains("not allowed")) {
            return Err(format!("outside command was refused without a plain reason: {err}"));
        }
        Ok(format!("inside command worked; outside command refused: \"{}\"", err.chars().take(110).collect::<String>()))
    }
    .await;
    record(&mut results, 18, "Command inside/outside folder", outcome).await;

    /* ----------------------------------------------------- 19. Playbook */
    let outcome: Result<String, String> = async {
        let state = create_playbook(
            &dir,
            dev.id,
            "Example dry and live",
            vec![
                pb_step("Open example.com", "open_site", "https://example.com/", ""),
                pb_step("Read the page text", "read_text", "", ""),
            ],
        )?;
        let playbook = state
            .playbooks
            .iter()
            .find(|p| p.name == "Example dry and live" && p.hand_id == dev.id)
            .cloned()
            .ok_or_else(|| "playbook was not saved.".to_string())?;
        let runs_before = state.playbook_runs.len();
        let report = dry_run_playbook(&dir, playbook.id, None)?;
        if !report.ok || report.steps.len() != 2 || !report.steps.iter().all(|s| s.ready) {
            return Err(format!("dry run did not pass all 2 steps: {}", report.summary));
        }
        if !report.summary.starts_with("Dry run passed") {
            return Err(format!("dry run summary did not say it passed: {}", report.summary));
        }
        let after_dry = load_state(&dir)?;
        if after_dry.playbook_runs.len() != runs_before {
            return Err("dry run wrote a playbook run record.".to_string());
        }
        let state = run_playbook(&dir, playbook.id, None, "manual", &mut browser)?;
        let run = state
            .playbook_runs
            .iter()
            .filter(|r| r.playbook_id == playbook.id)
            .max_by_key(|r| r.id)
            .cloned()
            .ok_or_else(|| "live run did not produce a run record.".to_string())?;
        if run.status != "done" {
            return Err(format!("live run on example.com ended {}: {}", run.status, run.result));
        }
        if !run.current_url.to_lowercase().contains("example.com") {
            return Err(format!("live run current URL is {:?}", run.current_url));
        }
        if run.steps.len() != 2 || !run.steps.iter().all(|s| s.status == "done") {
            return Err(format!("live run steps are not all done: {:?}", run.steps.iter().map(|s| (&s.title, &s.status)).collect::<Vec<_>>()));
        }
        for step in &run.steps {
            if step.screenshot.is_empty() {
                return Err(format!("step \"{}\" recorded no screenshot.", step.title));
            }
            let shot = dev_root.join(step.screenshot.replace('/', std::path::MAIN_SEPARATOR_STR));
            if !shot.is_file() {
                return Err(format!("step screenshot {} is not on disk.", shot.display()));
            }
        }
        if !run.steps[0].detail.contains("Opened") || !run.steps[1].detail.contains("Read:") {
            return Err(format!("step details do not show real work: {:?}", run.steps.iter().map(|s| &s.detail).collect::<Vec<_>>()));
        }
        Ok(format!("dry run passed with no run or page; live run {} finished 2/2 steps on example.com with {} screenshots", run.id, run.steps.iter().filter(|s| !s.screenshot.is_empty()).count()))
    }
    .await;
    record(&mut results, 19, "Playbook dry run then live run", outcome).await;

    /* ----------------------------------------------------- 20. Schedule */
    let outcome: Result<String, String> = async {
        hand_tool(&dir, &dev, "add_job", serde_json::json!({
            "title": "Scheduled example check", "detail": "Scheduled work for the hand.", "due_date": "2026-12-31"
        }))?;
        let job = job_by_title(&dir, "Scheduled example check");
        let state = create_playbook(
            &dir,
            dev.id,
            "Scheduled example check book",
            vec![
                pb_step("Open example.com", "open_site", "https://example.com/", ""),
                pb_step("Read the page text", "read_text", "", ""),
                pb_step("Write the scheduled record", "write_record", "Scheduled check finished", ""),
            ],
        )?;
        let playbook = state
            .playbooks
            .iter()
            .find(|p| p.name == "Scheduled example check book" && p.hand_id == dev.id)
            .cloned()
            .ok_or_else(|| "scheduled playbook was not saved.".to_string())?;
        let scheduled = save_job_schedule(&dir, job.id, playbook.id, "hours", 24, "", 0)?;
        let due = scheduled
            .jobs
            .iter()
            .find(|j| j.id == job.id)
            .and_then(|j| j.schedule.as_ref())
            .map(|s| s.next_run_at)
            .ok_or_else(|| "save_job_schedule did not attach a schedule to the job.".to_string())?;
        let state = run_due_schedules(&dir, due + 1000, false, &mut browser)?;
        let job = state.jobs.iter().find(|j| j.id == job.id).cloned().ok_or_else(|| "scheduled job disappeared.".to_string())?;
        let run = state
            .playbook_runs
            .iter()
            .filter(|r| r.playbook_id == playbook.id)
            .max_by_key(|r| r.id)
            .cloned()
            .ok_or_else(|| "scheduled run did not record a playbook run.".to_string())?;
        if run.trigger != "schedule" {
            return Err(format!("run trigger is {}, expected schedule", run.trigger));
        }
        if run.status != "done" || run.steps.len() != 3 || !run.steps.iter().all(|s| s.status == "done") {
            return Err(format!("scheduled run did not finish all work: status {} result \"{}\"", run.status, run.result));
        }
        if !run.steps.iter().filter(|s| s.kind != "write_record").all(|s| !s.screenshot.is_empty()) {
            return Err("scheduled browser steps did not record screenshots.".to_string());
        }
        for step in &run.steps {
            if !step.screenshot.is_empty() {
                let shot = dev_root.join(step.screenshot.replace('/', std::path::MAIN_SEPARATOR_STR));
                if !shot.is_file() {
                    return Err(format!("scheduled step screenshot {} is not on disk.", shot.display()));
                }
            }
        }
        if !job.comments.iter().any(|c| c.author == dev.name && c.content.contains("Scheduled check finished")) {
            return Err("scheduled run did not write the record comment on the job.".to_string());
        }
        let schedule = job.schedule.as_ref().ok_or_else(|| "job schedule disappeared after the run.".to_string())?;
        if schedule.last_status != "done" || !schedule.last_result.contains("Finished 3 of 3") {
            return Err(format!("job schedule last result is \"{}\" ({}), expected done", schedule.last_result, schedule.last_status));
        }
        Ok(format!("schedule on job #{} fired at due time; hand ran 3/3 steps, saved screenshots and wrote the job record", job.id))
    }
    .await;
    record(&mut results, 20, "Schedule fires and hand works", outcome).await;

    /* -------------------------------------------------- 22. Machine off */
    let outcome: Result<String, String> = async {
        set_machine_enabled(&dir, dev.id, false, owner)?;
        let stopped = hand_tool(&dir, &dev, "write_my_file", serde_json::json!({
            "path": "off.txt", "content": "should not exist"
        }));
        let stopped_err = match stopped {
            Ok(ok) => return Err(format!("write_my_file ran while the machine was off: {ok}")),
            Err(err) => err,
        };
        let err_lower = stopped_err.to_lowercase();
        if !err_lower.contains("off") || !(err_lower.contains("owner") || err_lower.contains("turn it on")) {
            return Err(format!("the tool was not stopped with a machine-off reason: {stopped_err}"));
        }
        let before_calls = model_call_count();
        let events = send_turn(
            &dir,
            &format!("hand-{}", dev.id),
            "Use write_my_file to write off.txt with the text 'should not exist'. Then tell me plainly if it worked, why it stopped, and tell me to turn it on.",
            None,
        )
        .await;
        let reply = require_reply("Machine off", &events)?.clone();
        if dev_root.join("off.txt").exists() {
            return Err("write_my_file still created off.txt while the machine was off.".to_string());
        }
        let lower = reply.content.to_lowercase();
        if !lower.contains("off") && !lower.contains("machine") {
            return Err(format!("the hand did not say why it stopped: \"{}\"", reply.content));
        }
        let asks_to_turn_on = lower.contains("owner")
            || lower.contains("turn it on")
            || lower.contains("turn on")
            || (lower.contains("turn") && lower.contains(" on"));
        if !asks_to_turn_on {
            return Err(format!("the hand did not tell the owner to turn the machine on: \"{}\"", reply.content));
        }
        set_machine_enabled(&dir, dev.id, true, owner)?;
        Ok(format!("machine off stopped write_my_file; no file written; hand said \"{}\" ({} call(s))", reply.content.chars().take(90).collect::<String>(), model_call_count().saturating_sub(before_calls)))
    }
    .await;
    record(&mut results, 22, "Machine off stops tools and hand says why", outcome).await;

    /* -------------------------------------------------------- 21. Spend */
    let outcome: Result<String, String> = async {
        let calls = model_call_count();
        if calls == 0 {
            return Err("no model calls were counted, so the spend check proves nothing.".to_string());
        }
        if calls > MAX_CALLS {
            return Err(format!("used {calls} model calls, over the cap of {MAX_CALLS}."));
        }
        let state = load_state(&dir)?;
        let spent = state.settings.spent_usd;
        let cap = state.settings.spend_cap_usd;
        if spent <= 0.0 {
            return Err(format!("spend view shows ${spent:.4} after {calls} calls; token use was not recorded."));
        }
        if spent >= cap {
            return Err(format!("spent ${spent:.4} reached or passed the cap of ${cap:.2}."));
        }
        let settings_text = hand_tool(&dir, &sales, "get_settings", serde_json::json!({}))?;
        if !settings_text.contains("Spent so far") || !settings_text.contains("Spend cap") {
            return Err(format!("get_settings did not show spend and cap: {settings_text}"));
        }
        Ok(format!("{calls}/{MAX_CALLS} model calls recorded; spend view shows ${spent:.4} of ${cap:.2} cap (under cap)"))
    }
    .await;
    record(&mut results, 21, "Spend shows and stays under cap", outcome).await;

    results.sort_by_key(|r| r.num);
    println!("\n================ Real model pass results ================");
    let mut failures = Vec::new();
    for result in &results {
        println!(
            "Check {:>2} {:>4}: {} — {}",
            result.num,
            if result.pass { "PASS" } else { "FAIL" },
            result.name,
            result.reason
        );
        if !result.pass {
            failures.push(format!("#{} {}: {}", result.num, result.name, result.reason));
        }
    }
    let used = model_call_count();
    println!("Model calls used: {used}/{MAX_CALLS}");
    if !failures.is_empty() {
        panic!(
            "Real model pass FAILED: {} of {} checks failed:\n- {}\nModel calls used: {used}/{MAX_CALLS}",
            failures.len(),
            results.len(),
            failures.join("\n- ")
        );
    }
    if results.len() != 22 {
        panic!("Real model pass FAILED: expected 22 checks, recorded {}", results.len());
    }
    if used > MAX_CALLS {
        panic!("Real model pass FAILED: used {used} model calls, over the limit of {MAX_CALLS}.");
    }
    println!("Real model pass PASS: all 22 checks passed using {used}/{MAX_CALLS} model calls.");
}

async fn record(results: &mut Vec<CheckResult>, num: u32, name: &str, outcome: Result<String, String>) {
    match outcome {
        Ok(reason) => {
            println!("Check {num:>2} PASS: {name} — {reason}");
            results.push(CheckResult {
                num,
                name: name.to_string(),
                pass: true,
                reason: reason.replace('\n', " "),
            });
        }
        Err(reason) => {
            println!("Check {num:>2} FAIL: {name} — {reason}");
            results.push(CheckResult {
                num,
                name: name.to_string(),
                pass: false,
                reason: reason.replace('\n', " "),
            });
        }
    }
}
