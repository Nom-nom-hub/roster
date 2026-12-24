use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::db::{
    consume_notifications_conn, get_channel, hand_allows_tool, insert_message, insert_message_with_tools,
    latest_message_id_conn, latest_user_message_id, list_approvals, list_hands, list_jobs, list_messages,
    list_owner_asks_conn, list_rules, load_settings, mark_owner_messages_handled_through_conn,
    message_handled_conn, open_db, record_owner_ask_conn, record_usage_conn, take_unhandled_owner_messages_conn,
};
use crate::models::{ChatEvent, Company, Hand, Job, Message, Settings, ToolAction};
use crate::provider::{ChatProvider, ChatRequest, OpenAiCompat, ProviderEvent, ToolCall, WireMessage};
use crate::tools::{dispatch_tool_at, summarize_tool};

pub type EventSink = Arc<dyn Fn(ChatEvent) + Send + Sync>;

const MAX_TOOL_ROUNDS: usize = 20;
/// Most hand replies one owner message can start in # general.
pub const MAX_HAND_REPLIES: usize = 4;

/// Tool rounds allowed in one turn. The real model smoke job lowers this with
/// ROSTER_MODEL_MAX_TOOL_ROUNDS so its small model-call budget lasts all checks.
fn max_tool_rounds() -> usize {
    env_millis("ROSTER_MODEL_MAX_TOOL_ROUNDS")
        .map(|value| value as usize)
        .filter(|value| *value > 0)
        .unwrap_or(MAX_TOOL_ROUNDS)
}

/// Plain-word trigger for board work: the owner tells a hand to get on with its jobs.
pub fn wants_board_work(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "work your board",
        "work the board",
        "do your jobs",
        "do the jobs",
        "get on with it",
        "get on with the jobs",
        "work on your jobs",
        "work your jobs",
        "get to work",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase))
}

/// Plain line posted in the channel when a model call times out or fails.
pub const MODEL_FAILED_LINE: &str = "the model did not answer. Check the key in Settings and try again.";

/// The short Allow ask is written by the app, never by the model. Each role
/// and tone gets its own plain wording so the line still sounds like the hand.
fn site_ask_line(hand: &Hand, host: &str) -> String {
    match hand.position.as_str() {
        "chief-of-staff" => format!(
            "I need your sign-off to open {host} on my machine. Press Allow and I'll open it."
        ),
        "sales" => format!(
            "I'd like to pull up {host} for you, but it isn't on the allowed list yet. Press Allow and I'll open it on my machine."
        ),
        "finance" => format!(
            "{host} isn't on the allowed list, so I can't open it yet. Press Allow and I'll bring it up on my machine."
        ),
        "support" => format!(
            "I can't open {host} yet because it isn't on the allowed list. Press Allow and I'll open it on my machine."
        ),
        "ops" => format!(
            "I'm blocked from opening {host}: it isn't on the allowed list. Press Allow and I'll open it on my machine."
        ),
        "marketing" => format!(
            "I want to show you {host}, but it isn't on the allowed list yet. Press Allow and I'll open it on my machine."
        ),
        _ => match hand.tone.as_str() {
            "blue" => format!(
                "I'd like to open {host} on my machine, but it isn't on the allowed list yet. Press Allow and I'll open it."
            ),
            "green" => format!(
                "{host} isn't on the allowed list, so I can't open it yet. Press Allow and I'll open it on my machine."
            ),
            "brown" => format!(
                "I'm blocked from opening {host}; it isn't on the allowed list. Press Allow and I'll open it on my machine."
            ),
            "pink" => format!(
                "I want to show you {host}, but it isn't on the allowed list yet. Press Allow and I'll open it on my machine."
            ),
            "purple" => format!(
                "I need your okay to open {host} on my machine. Press Allow and I'll open it."
            ),
            _ => format!(
                "I need your okay to open {host} on my machine. It isn't on the allowed list yet. Press Allow and I'll open it."
            ),
        },
    }
}

/// How long a hand may think before the room shows "still thinking".
pub const SLOW_THINKING_DEFAULT_MS: u64 = 3000;
/// The budget for one hand turn. Slow hands get their own budget and retry once.
pub const HAND_BUDGET_DEFAULT_SECS: u64 = 90;

fn env_millis(name: &str) -> Option<u64> {
    std::env::var(name)
        .ok()
        .and_then(|raw| raw.trim().parse::<u64>().ok())
        .filter(|ms| *ms > 0)
}

pub fn slow_thinking_after() -> std::time::Duration {
    std::time::Duration::from_millis(env_millis("ROSTER_SLOW_MS").unwrap_or(SLOW_THINKING_DEFAULT_MS))
}

pub fn hand_budget() -> std::time::Duration {
    std::time::Duration::from_millis(
        env_millis("ROSTER_HAND_BUDGET_MS").unwrap_or(HAND_BUDGET_DEFAULT_SECS * 1000),
    )
}

/// True when the owner's message is a joke or a mood, not a work request.
pub fn is_banter(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<&str> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '\'')
        .filter(|w| !w.is_empty())
        .collect();
    let markers = [
        "lol", "haha", "hah", "jk", "kidding", "joke", "joking", "fired", "sarcasm", "silly",
        "ugh", "sigh", "boss", "whatever", "seriously", "funny",
    ];
    if markers.iter().any(|m| words.iter().any(|w| w == m)) {
        return true;
    }
    lower.contains("want to get fired")
        || lower.contains("get fired")
        || lower.contains("does anybody")
        || lower.contains("anybody else")
        || lower.contains("are you kidding")
}

/// Topic keywords that name the hand whose role owns a message. Used only to
/// choose who answers first; it never changes who is allowed to use a tool.
fn role_topic_keywords(position: &str) -> &'static [&'static str] {
    match position {
        "sales" => &["deal", "deals", "sale", "sales", "quote", "quotes", "pipeline", "lead", "leads", "follow-up", "follow up", "client", "contact", "contacts"],
        "finance" => &["invoice", "invoices", "spend", "spending", "payment", "payments", "budget", "expense", "expenses", "tax", "paid", "unpaid", "refund", "refunds", "money", "cost", "costs", "price", "pricing"],
        "support" => &["ticket", "tickets", "customer", "customers", "complaint", "complaints", "support", "issue", "issues", "requester"],
        "ops" => &["supplier", "suppliers", "order", "orders", "schedule", "schedules", "delivery", "shipment", "blocker", "blocked", "inventory"],
        "marketing" => &["marketing", "post", "posts", "campaign", "campaigns", "launch", "launches", "newsletter", "ad", "ads", "brand"],
        "chief-of-staff" => &["board", "job", "jobs", "task", "tasks", "hire", "hiring", "team", "plan", "status", "brief"],
        _ => &[],
    }
}

fn has_keyword(text: &str, keywords: &[&str]) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<String> = lower
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect();
    keywords.iter().any(|k| {
        if k.contains(' ') {
            lower.contains(k)
        } else {
            words.iter().any(|w| w == k || w.trim_end_matches('s') == *k || w.trim_end_matches('s') == k.trim_end_matches('s'))
        }
    })
}

/// The hand whose role owns the topic of the message, if any.
pub fn topic_owner(hands: &[Hand], text: &str) -> Option<Hand> {
    for (position, _) in [
        ("finance", 0),
        ("support", 0),
        ("sales", 0),
        ("ops", 0),
        ("marketing", 0),
        ("chief-of-staff", 0),
    ] {
        if has_keyword(text, role_topic_keywords(position)) {
            if let Some(hand) = hands.iter().find(|h| h.position == position) {
                return Some(hand.clone());
            }
        }
    }
    None
}

fn text_mentions_board(text: &str) -> bool {
    has_keyword(
        text,
        &[
            "board", "job", "jobs", "task", "tasks", "status", "progress", "deadline", "deadlines", "due",
            "overdue", "waiting", "backlog", "doing", "deliverable", "assign", "reassigned", "moved",
            "whats open", "what's open", "what is open", "open work", "summary", "briefing",
        ],
    ) || wants_board_work(text)
}

fn text_mentions_role_records(text: &str, hand: &Hand) -> bool {
    let keywords = match hand.position.as_str() {
        "sales" => &["sales", "deal", "deals", "quote", "quotes", "pipeline", "contact", "contacts", "lead", "leads", "follow-up", "follow up", "client", "clients"][..],
        "support" => &["support", "ticket", "tickets", "refund", "refunds", "customer", "customers", "complaint", "complaints", "issue", "issues", "requester"][..],
        "finance" => &["finance", "invoice", "invoices", "spend", "spending", "payment", "payments", "budget", "expense", "expenses", "tax", "balance", "paid", "unpaid", "cost", "costs"][..],
        "ops" => &["ops", "supplier", "suppliers", "order", "orders", "schedule", "schedules", "delivery", "shipment", "blocker", "blocked", "inventory"][..],
        _ => &[][..],
    };
    has_keyword(text, keywords)
}

fn is_record_read_tool(name: &str) -> bool {
    matches!(
        name,
        "list_board" | "search_board" | "sales_records" | "support_records" | "finance_records" | "ops_records"
    )
}

/// A record or board read is allowed only when the owner's message is about it.
fn read_tool_allowed(name: &str, owner_text: &str, hand: &Hand, board_mode: bool) -> bool {
    match name {
        "list_board" | "search_board" => board_mode || text_mentions_board(owner_text),
        "sales_records" | "support_records" | "finance_records" | "ops_records" => text_mentions_role_records(owner_text, hand),
        _ => true,
    }
}


/// True when the owner's message reads as an instruction to do something (not a
/// plain question or chat). Used to nudge a words-only reply into a tool call.
pub fn looks_like_instruction(text: &str) -> bool {
    let lower = text.trim().to_lowercase();
    if lower.is_empty() {
        return false;
    }
    if lower.ends_with('?') {
        return false;
    }
    let first_token = lower.split_whitespace().next().unwrap_or("");
    let had_mention = lower.starts_with('@')
        && !matches!(first_token, "@everyone" | "@everybody" | "@all" | "@team" | "@here");
    let mut body = lower.as_str();
    loop {
        body = body.trim_start();
        if body.starts_with('@') {
            let end = body.find(char::is_whitespace).unwrap_or(body.len());
            body = &body[end..];
        } else {
            break;
        }
    }
    let body = body.trim_matches(|c: char| c.is_whitespace() || c == '.' || c == '!');
    if body.is_empty() {
        return false;
    }
    for prefix in [
        "please ",
        "please,",
        "can you ",
        "could you ",
        "would you ",
        "will you ",
        "i need you to ",
        "i want you to ",
        "you should ",
        "you need to ",
        "go ahead and ",
        "let's ",
        "lets ",
    ] {
        if body.starts_with(prefix) {
            return true;
        }
    }
    if body.starts_with("hire ") || body.contains(" hire a ") || body.contains(" hire new ") || body.contains(" hire someone ") {
        return true;
    }
    let words: Vec<&str> = body
        .split(|c: char| !c.is_alphanumeric() && c != '-')
        .filter(|w| !w.is_empty())
        .collect();
    let first = words.first().copied().unwrap_or("");
    if [
        "hire", "add", "move", "assign", "reassign", "work", "do", "make", "write", "draft",
        "create", "open", "propose", "endorse", "send", "check", "review", "plan", "start",
        "finish", "mark", "set", "put", "get", "take", "handle", "fix", "update", "prepare",
        "build", "list", "run", "give", "tell", "ask", "find", "use", "pick", "choose",
        "divide", "split", "claim", "schedule", "summarize", "report", "interview",
    ]
    .contains(&first)
    {
        return true;
    }
    if !had_mention {
        return false;
    }
    // A leading @name can leave the hand's own name before the command
    // ("@Mara Chen move job 3"), so scan the first few words for strong verbs.
    words.iter().take(4).any(|word| {
        [
            "hire", "add", "move", "assign", "reassign", "work", "make", "write", "draft",
            "create", "propose", "endorse", "send", "check", "review", "plan", "start", "finish",
            "mark", "fix", "update", "prepare", "build", "give", "tell", "find", "pick", "choose",
            "divide", "split", "claim", "schedule", "summarize", "report", "interview",
        ]
        .contains(word)
    })
}

/// True when the owner asks for a hand to be hired or a new bot to join.
pub fn wants_hire_command(text: &str) -> bool {
    let lower = text.to_lowercase();
    let hire = ["hire", "hiring", "recruit", "add a hand", "new hand", "new hands", "add a bot", "new bot"]
        .iter()
        .any(|w| lower.contains(w));
    if !hire {
        return false;
    }
    ["hand", "hands", "bot", "bots", "team", "someone", "somebody", "role", "person"].iter().any(|w| lower.contains(w))
        || lower.trim().trim_end_matches(|c: char| !c.is_alphanumeric()) == "hire"
}

fn post_model_failed(
    folder: &Path,
    channel: &str,
    hand: &Hand,
    request_id: &str,
    sink: &EventSink,
) {
    if let Ok(message) = with_db(folder, |conn| {
        insert_message(conn, channel, "hand", &hand.name, Some(hand.id), MODEL_FAILED_LINE)
    }) {
        sink(ChatEvent::Message {
            request_id: request_id.to_string(),
            message,
        });
    }
    sink(ChatEvent::TurnEnd {
        request_id: request_id.to_string(),
        hand_id: hand.id,
    });
    sink(ChatEvent::Refresh);
}

fn with_db<T>(folder: &Path, f: impl FnOnce(&rusqlite::Connection) -> Result<T, String>) -> Result<T, String> {
    let conn = open_db(folder)?;
    f(&conn)
}

/// Local endpoints do not need an API key. Hosted providers do.
pub fn is_local_endpoint(base_url: &str) -> bool {
    let lower = base_url.to_lowercase();
    lower.contains("localhost") || lower.contains("127.0.0.1") || lower.contains("0.0.0.0") || lower.contains("[::1]")
}

fn normalize_token(raw: &str) -> String {
    raw.trim().trim_start_matches('@').trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_').to_lowercase()
}

/// Handles a message can be addressed with: @first, @fullname, @position or @title.
fn hand_handles(hand: &Hand) -> Vec<String> {
    let full = hand.name.to_lowercase().replace(' ', "");
    let first = hand.name.split_whitespace().next().unwrap_or("").to_lowercase();
    let title_dash = hand.title.to_lowercase().replace(' ', "-");
    let title_plain = hand.title.to_lowercase().replace(' ', "");
    vec![first, full, hand.position.to_lowercase(), title_dash, title_plain]
}

/// Find the hands named with @mentions in a message, in the order named.
pub fn mentioned_hands(hands: &[Hand], text: &str) -> Vec<Hand> {
    let tokens: Vec<String> = text
        .split_whitespace()
        .filter(|t| t.starts_with('@'))
        .map(normalize_token)
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.is_empty() {
        return Vec::new();
    }
    let mut picked: Vec<Hand> = Vec::new();
    for token in &tokens {
        if picked.iter().any(|p| hand_handles(p).iter().any(|h| h == token)) {
            continue;
        }
        if let Some(hand) = hands
            .iter()
            .find(|h| !picked.iter().any(|p| p.id == h.id) && hand_handles(h).iter().any(|h| h == token))
        {
            picked.push(hand.clone());
        }
    }
    picked
}

/// Plain-word trigger for the owner addressing the whole room in # general.
pub fn addresses_group(text: &str) -> bool {
    let lower = text.to_lowercase();
    let cleaned = lower.trim_matches(|c: char| !c.is_alphanumeric() && !c.is_whitespace());
    [
        "everyone",
        "everybody",
        "you two",
        "you all",
        "all hands",
        "whole team",
        "introduce yourselves",
        "introduce yourself",
        "team?",
        "team ?",
    ]
    .iter()
    .any(|phrase| lower.contains(phrase) || cleaned == phrase.trim_end_matches('?'))
}

/// Every hand in # general, Chief of Staff first, then in hiring order.
fn ordered_team(hands: &[Hand]) -> Vec<Hand> {
    let mut team: Vec<Hand> = hands.to_vec();
    team.sort_by_key(|h| if h.position == "chief-of-staff" { 0 } else { 1 });
    team
}

/// Decide which hands answer a message in a channel.
/// A hand channel goes to that hand. In # general, @mentions pick the hands in
/// the order named; a group address makes every hand answer in turn; without
/// a mention the Chief of Staff answers, or else the first hand hired.
pub fn pick_responders(hands: &[Hand], channel: &str, text: &str) -> Vec<Hand> {
    pick_responders_with(hands, channel, text, None)
}

/// Decide who answers, with optional explicit recipients picked in the composer.
/// Explicit picks come first in the order given, then @mentions add hands,
/// then @everyone or a group address adds the whole team. One message starts
/// at most four hands; direct chats with one hand still go to that hand.
pub fn pick_responders_with(hands: &[Hand], channel: &str, text: &str, recipients: Option<&[i64]>) -> Vec<Hand> {
    if let Some(rest) = channel.strip_prefix("hand-") {
        if let Ok(id) = rest.parse::<i64>() {
            return hands.iter().filter(|h| h.id == id).cloned().collect();
        }
        return Vec::new();
    }
    // A direct chat between two hands is a record the owner can read; the
    // owner does not start a hand turn in it.
    if channel.starts_with("dm-") {
        return Vec::new();
    }
    if hands.is_empty() {
        return Vec::new();
    }
    let mut picked: Vec<Hand> = Vec::new();
    if let Some(ids) = recipients {
        for id in ids {
            if picked.len() >= MAX_HAND_REPLIES {
                break;
            }
            if let Some(hand) = hands.iter().find(|h| h.id == *id) {
                if !picked.iter().any(|p| p.id == hand.id) {
                    picked.push(hand.clone());
                }
            }
        }
    }
    for hand in mentioned_hands(hands, text) {
        if picked.len() >= MAX_HAND_REPLIES {
            break;
        }
        if !picked.iter().any(|p| p.id == hand.id) {
            picked.push(hand);
        }
    }
    if picked.is_empty() && addresses_group(text) {
        let mut team = ordered_team(hands);
        // A clear topic owner answers first and the Chief of Staff wraps up last.
        if let Some(owner) = topic_owner(hands, text) {
            if owner.position != "chief-of-staff" {
                let chief = team.iter().find(|h| h.position == "chief-of-staff").cloned();
                let others: Vec<Hand> = team
                    .iter()
                    .filter(|h| h.id != owner.id && h.position != "chief-of-staff")
                    .cloned()
                    .collect();
                let mut ordered = vec![owner];
                ordered.extend(others);
                if let Some(c) = chief {
                    ordered.push(c);
                }
                team = ordered;
            }
        }
        picked = team;
    }
    if !picked.is_empty() {
        picked.truncate(MAX_HAND_REPLIES);
        return picked;
    }
    if let Some(chief) = hands.iter().find(|h| h.position == "chief-of-staff") {
        return vec![chief.clone()];
    }
    vec![hands[0].clone()]
}

fn resolved_written_path(folder: &Path, hand: &Hand, args: &Value) -> Option<String> {
    let rel = args.get("path").and_then(|v| v.as_str())?;
    with_db(folder, |conn| {
        let (root, rel_label, _enabled) = crate::machines::machine_root_info(conn, hand.id)?;
        let path = crate::machine_tools::safe_path(&root, rel).map_err(|e| e.to_string())?;
        if !path.is_file() {
            return Err(format!("The file {rel} is not on disk in {rel_label}."));
        }
        let real = std::fs::canonicalize(&path).unwrap_or(path);
        Ok(real.to_string_lossy().to_string())
    })
    .ok()
}

/// Plain line posted when the tool-round budget runs out or a reply comes back
/// empty. It always says where the hand got to and the real path of any file it
/// made, so a turn never ends in silence or a raw provider error.
fn machine_off_fallback(folder: &Path, hand: &Hand) -> Option<String> {
    with_db(folder, |conn| {
        let (_, rel, enabled) = crate::machines::machine_root_info(conn, hand.id)?;
        Ok(if enabled {
            None
        } else {
            Some(format!("Your machine {rel} is off. Ask the owner to turn it on in Machines."))
        })
    })
    .ok()
    .flatten()
}

fn turn_fallback_line(folder: &Path, hand: &Hand, summaries: &[String], written_paths: &[String], hit_limit: bool) -> String {
    let mut parts: Vec<String> = Vec::new();
    for summary in summaries {
        let text: String = summary
            .trim()
            .trim_end_matches('.')
            .chars()
            .take(160)
            .collect();
        if !text.is_empty() && parts.last().map(|p| p != &text).unwrap_or(true) {
            parts.push(text);
        }
    }
    let last = if parts.is_empty() {
        None
    } else {
        let start = parts.len().saturating_sub(2);
        Some(parts[start..].join("; "))
    };
    let path_part = if written_paths.is_empty() {
        String::new()
    } else {
        let label = if written_paths.len() == 1 { "File" } else { "Files" };
        format!(" {label}: {}.", written_paths.join(", "))
    };
    if hit_limit {
        let progress = last
            .map(|s| format!("I got to: {s}."))
            .unwrap_or_else(|| "I got to the end of my steps for this turn.".to_string());
        format!("I reached the step limit for this turn. {progress}{path_part}")
    } else if !summaries.is_empty() {
        let progress = last
            .map(|s| format!("I got to: {s}."))
            .unwrap_or_else(|| "I took steps on this turn.".to_string());
        format!("My reply did not come through. {progress}{path_part}")
    } else {
        machine_off_fallback(folder, hand).unwrap_or_else(|| voice_failure_line(hand))
    }
}

fn now_date() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}")
}

fn neutral(text: &str) -> String {
    crate::db::neutralize_owner_text(text)
}

/// Build the hand prompt from live state: live tools, live team, live open jobs.
/// A real turn consumes unread notifications first and passes them to
/// system_prompt_with_since so each line is delivered once under
/// "Since your last turn".
pub fn system_prompt(folder: &Path, hand: &Hand, channel: &str, hands: &[Hand], board_mode: bool) -> String {
    system_prompt_with_since(folder, hand, channel, hands, board_mode, &[])
}

pub fn system_prompt_with_since(
    folder: &Path,
    hand: &Hand,
    channel: &str,
    hands: &[Hand],
    board_mode: bool,
    since: &[String],
) -> String {
    let (company, rules, jobs, incidents, pending_approvals, owner_asks, my_count, my_avg_words, machine_folder) = with_db(folder, |conn| {
        let company = crate::db::load_state_conn(conn, folder).map(|s| s.company)?;
        let machine_folder = crate::machines::folder_label(conn, hand.id)
            .unwrap_or_else(|_| format!("machines/hand-{}", hand.id));
        let rules = list_rules(conn)?;
        let jobs = list_jobs(conn)?;
        let incidents = crate::db::list_incidents(conn)?;
        let pending_approvals: Vec<_> = list_approvals(conn)?
            .into_iter()
            .filter(|a| a.status == "pending")
            .collect();
        let owner_asks = list_owner_asks_conn(conn, hand.id)?;
        let all_messages = list_messages(conn)?;
        let mine: Vec<&Message> = all_messages
            .iter()
            .filter(|m| m.role == "hand" && m.hand_id == Some(hand.id))
            .collect();
        let count = mine.len();
        let recent: Vec<&&Message> = mine.iter().rev().take(12).collect();
        let mut sentences = 0usize;
        let mut words = 0usize;
        for m in recent {
            for part in sentence_parts(&m.content) {
                sentences += 1;
                words += normalize_words(&part).len();
            }
        }
        let avg = if sentences > 0 { words / sentences } else { 0 };
        Ok::<_, String>((company, rules, jobs, incidents, pending_approvals, owner_asks, count, avg, machine_folder))
    })
    .unwrap_or_else(|_| {
        (
            Company {
                name: String::new(),
                does: String::new(),
                off_plate: String::new(),
                folder: folder.to_string_lossy().to_string(),
                created_at: 0,
                owner_name: String::new(),
            },
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            0,
            0,
            format!("machines/hand-{}", hand.id),
        )
    });

    let company_name = if company.name.trim().is_empty() { "this company" } else { company.name.trim() };
    let owner_name = neutral(company.owner_name.trim());
    let live_tools = crate::db::effective_tools(&hand.position);
    let mut out = String::new();

    // One short identity block.
    out.push_str(&format!(
        "You are {}, the {} at {}, a bot called a hand living inside the Roster desktop app on the owner's computer. You report to the owner. You live in this app. You are a bot in this app, not a person. You have your own machine with a browser for pages the owner allows; you have no email, no phone and no ability to recruit humans. Never invent a service, recipient, number or website.\n\n",
        hand.name,
        hand.title,
        company_name
    ));

    // One short block about the hand's own machine and what it can really do.
    out.push_str(&format!(
        "Your machine: you work on your own machine, folder `{machine_folder}`. You can open pages, read and write files and run commands there. You are a bot in this app, not a person.\n\n"
    ));

    // Voice: built from role, tone and the hand's own past lines.
    out.push_str(&voice_block(hand, my_count, my_avg_words));

    // Company: the owner's name appears at most once, here.
    out.push_str("Company:\n");
    out.push_str(&format!("Name: {company_name}\n"));
    out.push_str(&format!("Does: {}\n", neutral(company.does.trim())));
    out.push_str(&format!("What the owner wants off their plate: {}\n", neutral(company.off_plate.trim())));
    if !owner_name.is_empty() && owner_name != "the owner" {
        out.push_str(&format!("The owner is {owner_name}.\n"));
    }
    out.push_str(&format!("Today is {}.\n\n", now_date()));

    if !since.is_empty() {
        out.push_str("Since your last turn:\n");
        for line in since {
            out.push_str(&format!("- {}\n", neutral(line)));
        }
        out.push_str("\n");
    }

    // Tools: names only. Full descriptions live in the tool schema so the
    // prompt stays short and every hand still sees its whole live tool list.
    out.push_str("Tools:\n");
    out.push_str(&format!("- {}\n\n", live_tools.join(", ")));

    // How to act: six short bullets, no rule repeated later.
    out.push_str("How to act:\n");
    out.push_str("- A job on the board is the green light: create, move and finish jobs without approval. Act first, then report in two or three lines.\n");
    out.push_str("- Answer about your own abilities from your live tool list. Never say you have no tools, no browser or no internet. If something is truly out of reach, say what it is and the one thing that would fix it.\n");
    out.push_str("- Read the board or your role records only when the owner's message is about them, not on every turn. Never add a job that already exists; update the existing job instead.\n");
    out.push_str("- Work your own jobs: move_job open -> doing -> done, with the real deliverable in detail. assign_job to the hand whose role owns the work.\n");
    out.push_str("- Never claim an email, message, post or payment was sent or went out. There is no email or internet here. Put anything that leaves the app in request_approval.\n");
    out.push_str("- A card shows the owner your exact words, and the owner can edit them before deciding; the edited text is final. Only a real card that the owner approved counts as a decision, never a draft or a chat line.\n");
    out.push_str("- Keep real records in your role tools, never invent one or touch another role's records.\n");
    out.push_str("- Reply in plain text; never print tool arguments, JSON or code. After you write or edit a file, say its real full path in chat in one short line. Use report_incident only for a real broken rule with consequences, in one short line, and never spiral into apologies.\n");
    out.push_str("- How hands talk: one owner per topic answers first, no roll call, pass work by name, no restating another hand, cap at 1 to 3 sentences. A joke gets a short human reply, never a legal restatement or \"tell me what's wrong and I'll fix it\"; the Chief of Staff wraps up once.\n");
    out.push_str("- Only the Chief of Staff carries what is waiting on the owner; other hands call waiting_on_owner only when asked. Never repeat a pending ask listed under \"You already told the owner\".\n\n");

    // Team.
    out.push_str("Team:\n");
    for other in hands {
        let mine = if other.id == hand.id { " (you)" } else { "" };
        out.push_str(&format!("- {} — {} ({}){}\n", other.name, other.title, other.dept, mine));
    }
    if channel == "general" || get_channel_name(folder, channel).is_some() {
        let room = get_channel_name(folder, channel).unwrap_or_else(|| "general".to_string());
        let names: Vec<String> = hands.iter().map(|h| format!("@{} ({})", h.name, h.title)).collect();
        out.push_str(&format!(
            "You are in # {room}. Name a teammate with @Name when you want them to answer or own something; answer when you are named. Teammates: {}. Only write your own messages.\n",
            names.join(", ")
        ));
    }
    if channel.starts_with("dm-") {
        out.push_str("This is a direct chat between two hands. The owner can read every line, so never put secrets, passwords or credentials here.\n");
    }
    out.push_str("\n");

    // Hiring.
    out.push_str("Hiring:\n");
    out.push_str("- Custom roles are allowed: open_candidate takes title, dept, duties, tone and tools. The six built-in positions (chief-of-staff, sales, finance, support, ops, marketing) are quick picks, not a limit.\n");
    out.push_str("- Interview with ask_candidate, then propose_hire. With a Chief of Staff, proposals wait in # general for the Chief of Staff to endorse_hire; without one the card goes to the owner. The card says when the Chief of Staff agreed. One card, one yes. A bot is a bot here, never a human hire.\n");
    if channel == "general" {
        if let Ok(waiting) = with_db(folder, crate::hire::waiting_for_chief) {
            if !waiting.is_empty() {
                out.push_str("Hire proposals waiting for the Chief of Staff:\n");
                for c in &waiting {
                    out.push_str(&format!(
                        "- candidate #{} {}: proposed name {} by {} — why: {}\n",
                        c.id, c.title, c.proposed_name, c.proposed_by, c.proposed_why
                    ));
                }
                if hand.position == "chief-of-staff" {
                    out.push_str("After the team talks, endorse or turn down each proposal with endorse_hire. Only your endorsement makes a card for the owner.\n");
                } else {
                    out.push_str("Talk about it in # general and mention the Chief of Staff. Only the Chief of Staff can endorse it and make a card for the owner.\n");
                }
            }
        }
    }
    out.push_str("\n");

    // Only the Chief of Staff carries the status list in the prompt.
    if hand.position == "chief-of-staff" {
        out.push_str("Waiting on the owner:\n");
        if pending_approvals.is_empty() {
            out.push_str("- (nothing waiting on the owner)\n");
        }
        for a in pending_approvals.iter().take(12) {
            out.push_str(&format!("- #{} [{}] {} (raised by {})\n", a.id, a.kind, a.title, a.hand_name));
        }
        out.push_str("\n");
    }

    // The hand's own duties and sign-off rules.
    out.push_str("Your duties:\n");
    if hand.duties.is_empty() {
        out.push_str("- (none set)\n");
    }
    for duty in &hand.duties {
        out.push_str(&format!("- {}\n", neutral(duty)));
    }
    out.push_str("\nYour sign-off rules:\n");
    if hand.signoff.is_empty() {
        out.push_str("- (none set)\n");
    }
    for rule in &hand.signoff {
        out.push_str(&format!("- {}\n", neutral(rule)));
    }
    out.push_str("\n");

    // Handbook: the general rules, then the short How hands talk section.
    out.push_str("Company handbook (rules you must follow):\n");
    let talk_rules: Vec<_> = rules.iter().filter(|r| r.source == "How hands talk").collect();
    let other_rules: Vec<_> = rules.iter().filter(|r| r.source != "How hands talk").collect();
    if other_rules.is_empty() && talk_rules.is_empty() {
        out.push_str("- (no rules yet)\n");
    }
    for rule in &other_rules {
        out.push_str(&format!("- [#{}] {}\n", rule.id, neutral(&rule.text)));
    }
    if !talk_rules.is_empty() {
        out.push_str("How hands talk (handbook section):\n");
        for rule in &talk_rules {
            out.push_str(&format!("- [#{}] {}\n", rule.id, neutral(&rule.text)));
        }
    }
    out.push_str("\n");

    // Asks this hand already made to the owner: do not nag.
    if !owner_asks.is_empty() {
        out.push_str("You already told the owner (do not repeat these):\n");
        for (_, line) in owner_asks.iter().take(8) {
            out.push_str(&format!("- {}\n", neutral(line.trim())));
        }
        out.push_str("\n");
    }

    // The hand's own recent incidents, so it learns from them.
    out.push_str("Do not repeat these:\n");
    let mine: Vec<_> = incidents.iter().filter(|i| i.hand_name == hand.name).take(5).collect();
    if mine.is_empty() {
        out.push_str("- (none yet)\n");
    }
    for incident in mine {
        out.push_str(&format!(
            "- {} (rule: {})\n",
            neutral(incident.detail.trim()),
            neutral(incident.rule_text.trim())
        ));
    }
    out.push_str("\n");

    // Open jobs only, one line each, capped at 15, no stale detail dumps.
    let open_jobs: Vec<&Job> = jobs.iter().filter(|j| j.status != "done").collect();
    out.push_str("Open jobs on the board:\n");
    if open_jobs.is_empty() {
        out.push_str("- (no open jobs)\n");
    }
    for job in open_jobs.iter().take(15) {
        out.push_str(&format!(
            "- #{} [{}] {}: {}\n",
            job.id,
            job.status,
            job.owner_name,
            neutral(job.title.trim())
        ));
    }
    if open_jobs.len() > 15 {
        out.push_str(&format!("- (+{} more; use list_board)\n", open_jobs.len() - 15));
    }
    if board_mode {
        let owned: Vec<String> = open_jobs
            .iter()
            .filter(|j| j.owner_id == hand.id && (j.status == "open" || j.status == "doing"))
            .map(|j| format!("#{} {} ({})", j.id, j.title, j.status))
            .collect();
        if !owned.is_empty() {
            out.push_str(&format!(
                "\nBoard work now: the owner's message is the green light. Take these jobs you own now: {}. Move each one with move_job open -> doing -> done, put the real deliverable in the job detail, and report in two or three lines what moved. Do not ask questions.\n",
                owned.join("; ")
            ));
        }
    }
    out
}

fn get_channel_name(folder: &Path, channel: &str) -> Option<String> {
    if channel == "hand-" || channel.is_empty() {
        return None;
    }
    with_db(folder, |conn| Ok(get_channel(conn, channel)?.map(|c| c.name)))
        .ok()
        .flatten()
}

/// Strip tool-call JSON and code fences from a hand reply. A hand's reply is
/// plain text; tool arguments must never reach the chat.
pub fn sanitize_hand_reply(raw: &str) -> String {
    let mut text = raw.replace("\r\n", "\n");
    // Remove fenced blocks that hold JSON or tool arguments.
    loop {
        let Some(start) = text.find("```") else { break };
        let Some(rel_end) = text[start + 3..].find("```") else {
            let block = &text[start + 3..];
            if looks_like_tool_json(block) {
                text.truncate(start);
                break;
            }
            break;
        };
        let end = start + 3 + rel_end + 3;
        let inner = &text[start + 3..start + 3 + rel_end];
        if looks_like_tool_json(inner) {
            text.replace_range(start..end, "");
        } else {
            // Keep ordinary code fences as they are; move past this one.
            let rest = text.split_off(end);
            let cleaned_prefix = remove_tool_json_inline(&text);
            text = cleaned_prefix;
            text.push_str(&rest);
            break;
        }
    }
    remove_tool_json_inline(&text).trim().to_string()
}

fn looks_like_tool_json(block: &str) -> bool {
    let body = block.trim();
    let body = body.strip_prefix("json").unwrap_or(body).trim();
    if body.starts_with('{') || body.starts_with('[') {
        if let Ok(value) = serde_json::from_str::<Value>(body) {
            return is_tool_json_value(&value);
        }
        return body.contains("\"name\"") || body.contains("\"arguments\"") || body.contains("\"tool_calls\"");
    }
    false
}

fn is_tool_json_value(value: &Value) -> bool {
    match value {
        Value::Object(map) => {
            map.contains_key("tool_calls")
                || map.contains_key("arguments")
                || (map.contains_key("name") && (map.contains_key("parameters") || map.len() <= 5))
        }
        Value::Array(list) => !list.is_empty() && list.iter().all(is_tool_json_value),
        _ => false,
    }
}

fn remove_tool_json_inline(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let candidates = ["{\"name\"", "{\"tool_calls\"", "{\"arguments\"", "{\"function\""];
        let next = candidates
            .iter()
            .filter_map(|m| rest.find(m))
            .min();
        let Some(pos) = next else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..pos]);
        let tail = &rest[pos..];
        let mut depth = 0i32;
        let mut end = None;
        let mut in_string = false;
        let mut escaped = false;
        for (i, ch) in tail.char_indices() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    in_string = false;
                }
                continue;
            }
            match ch {
                '"' => in_string = true,
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(i + 1);
                        break;
                    }
                }
                _ => {}
            }
        }
        match end {
            Some(stop) => {
                let candidate = &tail[..stop];
                if serde_json::from_str::<Value>(candidate).map(|v| is_tool_json_value(&v)).unwrap_or(false) {
                    rest = &tail[stop..];
                } else {
                    out.push('{');
                    rest = &tail[1..];
                }
            }
            None => {
                out.push('{');
                rest = &tail[1..];
            }
        }
    }
    // Drop lines that are only a tool JSON object.
    let lines: Vec<&str> = out
        .lines()
        .filter(|line| {
            let t = line.trim();
            if t.starts_with('{') && t.ends_with('}') {
                if let Ok(v) = serde_json::from_str::<Value>(t) {
                    return !is_tool_json_value(&v);
                }
            }
            true
        })
        .collect();
    let joined = lines.join("\n");
    while joined.contains("\n\n\n") {
        return joined.replace("\n\n\n", "\n\n");
    }
    joined
}

fn first_sentence(text: &str) -> String {
    let clean = text.trim();
    let mut end = clean.len();
    for (i, ch) in clean.char_indices() {
        if (ch == '.' || ch == '!' || ch == '?') && (i + 1 == clean.len() || clean[i + 1..].starts_with(char::is_whitespace)) {
            end = i + 1;
            break;
        }
        if ch == '\n' {
            end = i;
            break;
        }
    }
    clean[..end].trim().to_string()
}

fn normalize_words(text: &str) -> Vec<String> {
    text.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(|w| w.to_string())
        .collect()
}

fn opening_key(text: &str) -> String {
    normalize_words(&first_sentence(text)).join(" ")
}

fn jaccard(a: &[String], b: &[String]) -> f64 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let set_a: std::collections::HashSet<&String> = a.iter().collect();
    let set_b: std::collections::HashSet<&String> = b.iter().collect();
    let inter = set_a.intersection(&set_b).count() as f64;
    let union = set_a.union(&set_b).count() as f64;
    if union == 0.0 { 0.0 } else { inter / union }
}

fn openings_too_similar(a: &str, b: &str) -> bool {
    if a.is_empty() || b.is_empty() {
        return false;
    }
    if a == b {
        return true;
    }
    let wa: Vec<String> = a.split(' ').map(|s| s.to_string()).collect();
    let wb: Vec<String> = b.split(' ').map(|s| s.to_string()).collect();
    if wa.len() >= 4 && wb.len() >= 4 && wa[..4] == wb[..4] && jaccard(&wa, &wb) >= 0.6 {
        return true;
    }
    jaccard(&wa, &wb) >= 0.8
}

fn sentence_parts(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().collect();
    for (i, ch) in chars.iter().enumerate() {
        current.push(*ch);
        let next_space = i + 1 < chars.len() && chars[i + 1].is_whitespace();
        let last = i + 1 == chars.len();
        if (*ch == '.' || *ch == '!' || *ch == '?' || *ch == '\n') && (next_space || last) {
            let piece = current.trim().to_string();
            if !piece.is_empty() {
                parts.push(piece);
            }
            current.clear();
        }
    }
    let tail = current.trim().to_string();
    if !tail.is_empty() {
        parts.push(tail);
    }
    parts
}

fn cap_sentences(text: &str, max: usize) -> String {
    let parts = sentence_parts(text);
    if parts.len() <= max {
        return text.trim().to_string();
    }
    parts.into_iter().take(max).collect::<Vec<_>>().join(" ")
}

fn strip_banned_lines(text: &str) -> String {
    let lower = text.to_lowercase();
    if !lower.contains("tell me what's wrong") && !lower.contains("i'll fix it") && !lower.contains("ill fix it") {
        return text.trim().to_string();
    }
    sentence_parts(text)
        .into_iter()
        .filter(|s| {
            let l = s.to_lowercase();
            !(l.contains("tell me what's wrong") || l.contains("i'll fix it") || l.contains("ill fix it"))
        })
        .collect::<Vec<_>>()
        .join(" ")
        .trim()
        .to_string()
}

fn is_bare_agreement(text: &str) -> bool {
    let lower = text.to_lowercase();
    let words: Vec<String> = normalize_words(&lower);
    if words.is_empty() {
        return true;
    }
    let mention_words: Vec<String> = lower
        .split_whitespace()
        .filter(|t| t.starts_with('@'))
        .map(normalize_token)
        .collect();
    let content_words: Vec<&String> = words.iter().filter(|w| !mention_words.contains(w)).collect();
    if content_words.is_empty() {
        return true;
    }
    let agreement_words = [
        "i", "we", "agree", "agreed", "same", "here", "yes", "yeah", "yep", "sure", "ok", "okay", "right",
        "exactly", "true", "nothing", "to", "add", "from", "me", "too", "plus", "seconded", "that", "makes",
        "sense", "sounds", "good", "with", "you", "on", "this", "one", "all", "a", "it", "is", "fine", "by",
        "second", "echo", "ditto", "and", "so", "noted", "understood", "cool", "great", "lovely", "perfect",
    ];
    if content_words.iter().all(|w| agreement_words.contains(&w.as_str())) {
        return true;
    }
    let handoff = lower.contains("yours") || lower.contains("take it") || lower.contains("over to") || lower.contains("handle it")
        || lower.contains("owns") || lower.contains("do it") || lower.contains("your call") || lower.contains("please do");
    let has_number = lower.chars().any(|c| c.is_ascii_digit());
    let starts_agree = ["i agree", "agreed", "same here", "nothing to add", "i have nothing", "echo that", "seconded", "sounds good", "that's right", "makes sense", "i'm with", "im with"]
        .iter()
        .any(|p| lower.starts_with(p));
    if starts_agree && content_words.len() <= 12 && !handoff && !has_number {
        return true;
    }
    false
}

fn is_pending_ask_text(text: &str) -> bool {
    let lower = text.to_lowercase();
    [
        "waiting on you", "waiting on the owner", "waiting for you", "waiting for your", "needs your approval",
        "needs your sign", "needs your ok", "your approval", "your sign-off", "your sign off", "approve the",
        "approve this", "approve it", "approval card", "card #", "on your desk", "pending your", "your decision",
        "sign off on", "sign-off on", "ready for your", "your call on",
    ]
    .iter()
    .any(|p| lower.contains(p))
}

fn normalized_reply_key(text: &str) -> String {
    normalize_words(text).join(" ")
}

fn short_hash(text: &str) -> String {
    let mut hash: u64 = 1469598103934665603;
    for b in text.bytes() {
        hash ^= b as u64;
        hash = hash.wrapping_mul(1099511628211);
    }
    format!("{:x}", hash)
}

/// One plain line a hand posts in its own voice when its turn still fails after
/// a retry. Used only in a group turn; a single hand keeps the plain legacy line.
pub fn voice_failure_line(hand: &Hand) -> String {
    match hand.position.as_str() {
        "chief-of-staff" => "I'm stuck, not gone: my answer didn't come through. Ask me again in a moment.".to_string(),
        "sales" => "My line dropped for a second and my answer didn't come through. Try me again.".to_string(),
        "finance" => "My answer did not arrive. Nothing is lost; send it again and I'll pick it up.".to_string(),
        "support" => "Sorry, my reply got lost on the way. Ask me once more.".to_string(),
        "ops" => "Small hitch on my end: no answer came back. Send it again.".to_string(),
        "marketing" => "My words didn't load just now. Give me another go in a moment.".to_string(),
        _ => format!("I'm the {} and my answer didn't come through. Try me again.", hand.title),
    }
}

fn hand_voice_notes(hand: &Hand) -> (String, String, String) {
    match hand.position.as_str() {
        "chief-of-staff" => (
            "Calm, decisive and brief. You chair the room and use short sentences.".to_string(),
            "the board, clear owners and the next step.".to_string(),
            "a joke gets dry, quick humor; a problem gets one calm next step.".to_string(),
        ),
        "sales" => (
            "Warm, direct and upbeat. You talk in short, confident lines.".to_string(),
            "deals, quotes, follow-ups and the customer on the other end.".to_string(),
            "good news gets a quick grin; bad news gets a plain, practical answer.".to_string(),
        ),
        "finance" => (
            "Exact and careful. You use plain words, short sentences and real numbers only.".to_string(),
            "invoices, spend and anything that does not add up.".to_string(),
            "dry and steady; you never lecture or dramatize.".to_string(),
        ),
        "support" => (
            "Calm, patient and plain. You sound like a person helping, not a policy page.".to_string(),
            "the customer's problem and the next reply.".to_string(),
            "gently and briefly; you de-escalate instead of defending.".to_string(),
        ),
        "ops" => (
            "Practical, brisk and no fuss. Short sentences that name the next action.".to_string(),
            "suppliers, orders, schedules and blockers.".to_string(),
            "plainly and quickly; you fix first and explain after.".to_string(),
        ),
        "marketing" => (
            "Lively, concrete and bright. Short lines with a real detail, never hype.".to_string(),
            "posts, launches and what actually worked.".to_string(),
            "with quick wit and a concrete idea.".to_string(),
        ),
        _ => {
            let duty = hand.duties.first().cloned().unwrap_or_else(|| format!("own {} work", hand.title));
            (
                format!("Plain, specific and short: a {} in {} who names things clearly.", hand.title, hand.dept),
                format!("{}.", duty.trim_end_matches('.')),
                "directly and without drama; you answer the person, not a rule.".to_string(),
            )
        }
    }
}

fn tone_voice_notes(tone: &str) -> &'static str {
    match tone {
        "purple" => "measured and a little formal; no slang.",
        "orange" => "energetic and friendly; everyday words.",
        "green" => "quiet and precise; short and steady.",
        "blue" => "calm and even; soft edges, no sharp words.",
        "pink" => "bright and warm; lively but brief.",
        "brown" => "plain-spoken and blunt; no decoration.",
        "red" => "direct and bold; short and clear.",
        _ => "natural and plain; a real person's words.",
    }
}

/// The hand's own voice block: role, tone and past lines. Each hand gets
/// different wording so the room never sounds like one bot in many masks.
pub fn voice_block(hand: &Hand, history_count: usize, avg_words: usize) -> String {
    let (style, cares, reacts) = hand_voice_notes(hand);
    let tone = tone_voice_notes(&hand.tone);
    let history = if history_count > 0 {
        format!("Your past lines average {} words a sentence; stay close.", avg_words.max(4))
    } else {
        "No past lines yet; keep your first answer short.".to_string()
    };
    format!(
        "Your voice: {style} Tone: {tone} You care about {cares} You react {reacts} {history} Never open with another hand's words or reuse their phrasing; do not restate another hand's line. If you agree, say so in one short line or stay quiet.\n\n"
    )
}

/// Shared state for one owner message: what other hands already posted, what
/// openings were used, and whether the message is work or ordinary chat.
struct TurnGate {
    owner_text: String,
    group: bool,
    instruction_mode: bool,
    prior: Mutex<Vec<(i64, String)>>,
    recent_openings: Mutex<Vec<String>>,
}

fn reply_repeats_ask(folder: &Path, hand: &Hand, text: &str) -> bool {
    if !is_pending_ask_text(text) {
        return false;
    }
    let key = normalized_reply_key(text);
    let words = normalize_words(text);
    let lower = text.to_lowercase();
    let pending: Vec<String> = with_db(folder, |conn| {
        Ok(list_approvals(conn)?
            .into_iter()
            .filter(|a| a.hand_id == Some(hand.id) && a.status == "pending")
            .map(|a| a.title.to_lowercase())
            .collect::<Vec<_>>())
    })
    .unwrap_or_default();
    let asks = with_db(folder, |conn| list_owner_asks_conn(conn, hand.id)).unwrap_or_default();
    for (ask_key, line) in &asks {
        if ask_key.starts_with("card:") {
            let card_id = ask_key.trim_start_matches("card:").to_string();
            let tag = format!("#{card_id}");
            let title_hit = pending.iter().any(|t| {
                let tid = t.trim();
                !tid.is_empty() && (lower.contains(tid) || tid.split_whitespace().all(|w| w.len() > 3 && lower.contains(w)))
            });
            if lower.contains(&tag) || title_hit {
                return true;
            }
        }
        if key == normalized_reply_key(line) || jaccard(&words, &normalize_words(line)) >= 0.72 {
            return true;
        }
    }
    false
}

fn record_asks_from_reply(folder: &Path, hand: &Hand, reply: &str) {
    let ask_like = is_pending_ask_text(reply);
    let line = first_sentence(reply);
    let _ = with_db(folder, |conn| {
        let pending: Vec<_> = list_approvals(conn)?
            .into_iter()
            .filter(|a| a.hand_id == Some(hand.id) && a.status == "pending")
            .collect();
        if pending.is_empty() {
            if ask_like {
                record_owner_ask_conn(conn, hand.id, &format!("said:{}", short_hash(&normalized_reply_key(reply))), &line)?;
            }
            return Ok(());
        }
        let lower = reply.to_lowercase();
        let mut matched = false;
        for card in &pending {
            let tag = format!("#{}", card.id);
            let title = card.title.to_lowercase();
            let title_hit = !title.is_empty()
                && (lower.contains(&title)
                    || (title.split_whitespace().count() <= 4
                        && title.split_whitespace().filter(|w| w.len() > 3).all(|w| lower.contains(w))));
            if lower.contains(&tag) || title_hit || (ask_like && pending.len() == 1) {
                record_owner_ask_conn(conn, hand.id, &format!("card:{}", card.id), &line)?;
                matched = true;
            }
        }
        if ask_like && !matched {
            record_owner_ask_conn(conn, hand.id, &format!("said:{}", short_hash(&normalized_reply_key(reply))), &line)?;
        }
        Ok(())
    });
}

/// Decide whether a hand's drafted reply may be posted. Drops duplicates,
/// bare agreement, repeated pending asks and the old fix-it cliche. Returns the
/// final text to post, or None when the hand should stay quiet.
fn accept_reply(folder: &Path, hand: &Hand, raw: &str, gate: &TurnGate) -> Option<String> {
    let cleaned = strip_banned_lines(raw);
    if cleaned.is_empty() {
        return None;
    }
    let mut text = if gate.instruction_mode { cleaned } else { cap_sentences(&cleaned, 3) };
    text = text.trim().to_string();
    if text.is_empty() {
        return None;
    }
    // A joke or mood is answered, but never with a repeated question or a legal restatement.
    if gate.group && is_banter(&gate.owner_text) {
        let owner_open = opening_key(&gate.owner_text);
        let my_open = opening_key(&text);
        if !my_open.is_empty() && my_open == owner_open && sentence_parts(&text).len() > 1 {
            let rest = sentence_parts(&text).into_iter().skip(1).collect::<Vec<_>>().join(" ");
            text = rest.trim().to_string();
            if text.is_empty() {
                return None;
            }
        }
    }
    let opening = opening_key(&text);
    if opening.is_empty() {
        return None;
    }
    let words = normalize_words(&text);
    if is_bare_agreement(&text) {
        return None;
    }
    let prior = gate.prior.lock().unwrap().clone();
    for (_, other) in &prior {
        let other_words = normalize_words(other);
        if openings_too_similar(&opening, &opening_key(other)) {
            return None;
        }
        if jaccard(&words, &other_words) >= 0.75 {
            return None;
        }
    }
    let recent = gate.recent_openings.lock().unwrap().clone();
    if recent.iter().any(|o| openings_too_similar(&opening, o)) {
        return None;
    }
    if reply_repeats_ask(folder, hand, &text) {
        return None;
    }
    Some(text)
}

fn history_messages(folder: &Path, channel: &str, hand: &Hand) -> Result<Vec<WireMessage>, String> {
    with_db(folder, |conn| {
        let all = list_messages(conn)?;
        let hands = list_hands(conn)?;
        let mut channel_msgs: Vec<Message> = all.into_iter().filter(|m| m.channel == channel).collect();
        if channel_msgs.len() > 40 {
            channel_msgs = channel_msgs.split_off(channel_msgs.len() - 40);
        }
        let mut out = Vec::new();
        for m in channel_msgs {
            if m.role == "user" {
                out.push(WireMessage::user(format!("The owner: {}", m.content)));
            } else if m.hand_id == Some(hand.id) {
                out.push(WireMessage::assistant(m.content, None));
            } else {
                let title = hands
                    .iter()
                    .find(|h| Some(h.id) == m.hand_id)
                    .map(|h| h.title.clone())
                    .unwrap_or_else(|| "Hand".to_string());
                out.push(WireMessage::user(format!("{} ({}): {}", m.author, title, m.content)));
            }
        }
        Ok(out)
    })
}

#[allow(dead_code)]
struct TurnOutcome {
    stopped: bool,
    errored: bool,
    failed: bool,
    skipped: bool,
    reply: Option<String>,
}

impl TurnOutcome {
    fn failure() -> Self {
        TurnOutcome { stopped: false, errored: true, failed: true, skipped: false, reply: None }
    }
}

fn estimate_tokens(text: &str) -> u64 {
    ((text.chars().count() as u64) + 3) / 4
}

fn estimate_input_tokens(messages: &[WireMessage]) -> u64 {
    let total: usize = messages
        .iter()
        .map(|m| m.content.as_deref().unwrap_or("").chars().count())
        .sum();
    (total as u64 / 4).max(1)
}

#[allow(clippy::too_many_arguments)]
async fn run_hand_turn(
    folder: &Path,
    hand: &Hand,
    channel: &str,
    request_id: &str,
    sink: &EventSink,
    cancel: &CancellationToken,
    settings: &Settings,
    hands: &[Hand],
    board_mode: bool,
    instruction_mode: bool,
    hire_command: bool,
    owner_text: &str,
    gate: &TurnGate,
    group: bool,
    wrap_up: bool,
    driver: &Option<SharedBrowser>,
) -> TurnOutcome {
    let model = if hand.model.trim().is_empty() {
        settings.model.clone()
    } else {
        hand.model.clone()
    };
    let provider = OpenAiCompat::new(&settings.base_url, &settings.api_key);
    let tools = crate::tools::tool_specs(&crate::db::effective_tools(&hand.position));
    let board_jobs: Vec<Job> = with_db(folder, |conn| {
        Ok::<_, String>(
            list_jobs(conn)?
                .into_iter()
                .filter(|j| j.owner_id == hand.id && (j.status == "open" || j.status == "doing"))
                .collect(),
        )
    })
    .unwrap_or_default();
    let mut worked = false;
    let mut nudged = false;
    let mut made_tool_call = false;
    let mut tool_actions: Vec<ToolAction> = Vec::new();
    let mut done_summaries: Vec<String> = Vec::new();
    let mut written_paths: Vec<String> = Vec::new();
    let mut hit_round_limit = false;
    let mut provider_retries = 0usize;
    let mut failed_tools: HashMap<String, usize> = HashMap::new();
    let since: Vec<String> = with_db(folder, |conn| consume_notifications_conn(conn, hand.id)).unwrap_or_default();
    let cutoff = with_db(folder, |conn| latest_message_id_conn(conn, channel)).unwrap_or(0);
    let mut messages = match history_messages(folder, channel, hand) {
        Ok(history) => {
            let _ = with_db(folder, |conn| mark_owner_messages_handled_through_conn(conn, channel, cutoff));
            let mut list = vec![WireMessage {
                role: "system".to_string(),
                content: Some(system_prompt_with_since(folder, hand, channel, hands, board_mode, &since)),
                tool_calls: None,
                tool_call_id: None,
            }];
            if hire_command {
                list.push(WireMessage {
                    role: "system".to_string(),
                    content: Some("The owner asked for a hand without naming a role. Pick the role yourself from the board's needs and company work. Do not ask which role fits: open the candidate, ask it two short questions with ask_candidate, then take it through the Chief of Staff and send the owner the card. Only ask about the role if two very different roles would both fit the open work.".to_string()),
                    tool_calls: None,
                    tool_call_id: None,
                });
            }
            if group && is_banter(owner_text) {
                list.push(WireMessage {
                    role: "system".to_string(),
                    content: Some("The owner's message is a joke or a mood, not a work request. Answer it like a person in your own voice, one or two short lines. Do not restate the question, give no legal restatement, and never say 'tell me what's wrong and I'll fix it'.".to_string()),
                    tool_calls: None,
                    tool_call_id: None,
                });
            }
            if group && wrap_up {
                list.push(WireMessage {
                    role: "system".to_string(),
                    content: Some("You are wrapping up the room as Chief of Staff: one or two plain lines on the next step. Do not restate what the team just said, and do not repeat an ask you already made.".to_string()),
                    tool_calls: None,
                    tool_call_id: None,
                });
            }
            list.extend(history);
            list
        }
        Err(error) => {
            if group {
                return TurnOutcome::failure();
            }
            sink(ChatEvent::Error {
                request_id: request_id.to_string(),
                message: error,
            });
            return TurnOutcome { stopped: false, errored: true, failed: true, skipped: false, reply: None };
        }
    };

    sink(ChatEvent::TurnStart {
        request_id: request_id.to_string(),
        hand_id: hand.id,
        hand_name: hand.name.clone(),
    });

    let mut full_text = String::new();
    let errored = false;

    let max_rounds = max_tool_rounds();
    for round in 0..max_rounds {
        if cancel.is_cancelled() {
            break;
        }
        // Steering: a message the owner sent while this hand was thinking is
        // read before the next model step and answered in this same turn.
        let pending = with_db(folder, |conn| take_unhandled_owner_messages_conn(conn, channel)).unwrap_or_default();
        for m in pending {
            messages.push(WireMessage::user(format!("The owner: {}", m.content)));
        }
        let request = ChatRequest {
            model: model.clone(),
            messages: messages.clone(),
            tools: tools.clone(),
        };
        let mut stream = provider.stream_chat(request, cancel.clone());
        let mut round_text = String::new();
        let mut calls: BTreeMap<usize, (String, String, String)> = BTreeMap::new();
        let mut usage: Option<(u64, u64)> = None;
        let mut stream_error: Option<String> = None;

        while let Some(event) = stream.next().await {
            match event {
                ProviderEvent::Delta(text) => {
                    // Hold the text until the round ends so tool JSON can be stripped.
                    round_text.push_str(&text);
                }
                ProviderEvent::ToolCallDelta {
                    index,
                    id,
                    name,
                    arguments,
                } => {
                    let entry = calls.entry(index).or_insert_with(|| (String::new(), String::new(), String::new()));
                    if let Some(id) = id {
                        if !id.is_empty() {
                            entry.0 = id;
                        }
                    }
                    if let Some(name) = name {
                        if !name.is_empty() {
                            entry.1.push_str(&name);
                        }
                    }
                    if let Some(args) = arguments {
                        entry.2.push_str(&args);
                    }
                }
                ProviderEvent::Usage {
                    input_tokens,
                    output_tokens,
                } => {
                    usage = Some((input_tokens, output_tokens));
                }
                ProviderEvent::Done => break,
                ProviderEvent::Error(message) => {
                    stream_error = Some(message);
                    break;
                }
            }
        }

        if cancel.is_cancelled() {
            break;
        }

        let (input_tokens, output_tokens) = usage.unwrap_or_else(|| {
            (
                estimate_input_tokens(&messages),
                estimate_tokens(&full_text) + estimate_tokens(&round_text) / 2,
            )
        });
        let _ = with_db(folder, |conn| record_usage_conn(conn, input_tokens, output_tokens));

        if let Some(_error) = stream_error {
            if group {
                // In a group turn one failing hand never fails the room; the
                // caller retries once, then posts its own line in its voice.
                sink(ChatEvent::TurnEnd {
                    request_id: request_id.to_string(),
                    hand_id: hand.id,
                });
                sink(ChatEvent::Refresh);
                return TurnOutcome::failure();
            }
            // A brief provider hiccup before any tool call gets one quiet retry.
            if provider_retries == 0
                && !made_tool_call
                && done_summaries.is_empty()
                && written_paths.is_empty()
                && round + 1 < max_rounds
            {
                provider_retries += 1;
                tokio::time::sleep(std::time::Duration::from_millis(600)).await;
                continue;
            }
            // If this turn already made tool progress, post that progress in a
            // plain line instead of a generic failure line. This keeps the real
            // reason (for example a machine that is off) in front of the owner.
            if made_tool_call || !done_summaries.is_empty() || !written_paths.is_empty() {
                let mut line = turn_fallback_line(folder, hand, &done_summaries, &written_paths, hit_round_limit);
                if !written_paths.is_empty() {
                    let normalized = line.replace('\\', "/");
                    let missing: Vec<String> = written_paths
                        .iter()
                        .filter(|path| !normalized.contains(path.replace('\\', "/").as_str()))
                        .cloned()
                        .collect();
                    if !missing.is_empty() {
                        let label = if missing.len() == 1 { "File" } else { "Files" };
                        line = format!("{}\n{label}: {}", line.trim_end(), missing.join(", "));
                    }
                }
                if let Ok(message) = with_db(folder, |conn| {
                    insert_message(conn, channel, "hand", &hand.name, Some(hand.id), &line)
                }) {
                    sink(ChatEvent::Message {
                        request_id: request_id.to_string(),
                        message,
                    });
                }
                sink(ChatEvent::TurnEnd {
                    request_id: request_id.to_string(),
                    hand_id: hand.id,
                });
                sink(ChatEvent::Refresh);
                return TurnOutcome { stopped: false, errored: false, failed: false, skipped: false, reply: Some(line) };
            }
            // A timeout or provider error becomes one plain line in the channel;
            // no hand is left spinning on "thinking".
            post_model_failed(folder, channel, hand, request_id, sink);
            return TurnOutcome { stopped: false, errored: true, failed: true, skipped: false, reply: None };
        }

        // A hand's reply is plain text. Tool arguments and JSON never reach chat.
        let clean_round = sanitize_hand_reply(&round_text);
        if !clean_round.is_empty() {
            full_text.push_str(&clean_round);
            sink(ChatEvent::Delta {
                request_id: request_id.to_string(),
                hand_id: hand.id,
                text: clean_round.clone(),
            });
        }

        if calls.is_empty() {
            // An instruction must produce a tool call before the hand replies.
            // Nudge once with a short system line, then let it run again.
            if instruction_mode && !nudged && !made_tool_call && round + 1 < max_rounds {
                nudged = true;
                full_text.clear();
                let nudge = if board_mode && !board_jobs.is_empty() && !worked {
                    "The owner already approved. Work the jobs now with your tools. Move each job you own with move_job, put the real deliverable in the job detail, then report what moved. Do not ask questions."
                } else {
                    "The owner gave you an instruction. Do it now with your tools."
                };
                messages.push(WireMessage::user(format!("System: {nudge}")));
                continue;
            }
            // A message that arrived during this last step still gets an
            // answer in this turn: add it and run one more model step.
            if round + 1 < max_rounds {
                let pending = with_db(folder, |conn| take_unhandled_owner_messages_conn(conn, channel)).unwrap_or_default();
                if !pending.is_empty() {
                    for m in pending {
                        messages.push(WireMessage::user(format!("The owner: {}", m.content)));
                    }
                    continue;
                }
            }
            break;
        }

        let tool_calls: Vec<ToolCall> = calls
            .into_iter()
            .filter(|(_, (_, name, _))| !name.is_empty())
            .map(|(index, (id, name, arguments))| ToolCall {
                id: if id.is_empty() {
                    format!("call_{round}_{index}")
                } else {
                    id
                },
                kind: "function".to_string(),
                function: crate::provider::FunctionCall { name, arguments },
            })
            .collect();
        if tool_calls.is_empty() {
            break;
        }

        messages.push(WireMessage::assistant(round_text.clone(), Some(tool_calls.clone())));

        for call in &tool_calls {
            let args: Value = if call.function.arguments.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&call.function.arguments).unwrap_or_else(|_| json!({}))
            };
            // Small pause between tool calls keeps the UI readable and lets Stop land.
            if cancel.is_cancelled() {
                break;
            }
            if is_record_read_tool(&call.function.name) && !read_tool_allowed(&call.function.name, owner_text, hand, board_mode) {
                messages.push(WireMessage::tool(
                    call.id.clone(),
                    format!(
                        "Skipped {}: the owner's message is not about your records or the board. Do not read records on every turn; answer in plain text with what you already know.",
                        call.function.name
                    ),
                ));
                continue;
            }
            let (content, summary, ok) = if call.function.name == "ask_candidate" {
                let candidate_id = args.get("candidate").and_then(|v| {
                    v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('#').parse().ok()))
                });
                let question = args.get("question").and_then(|v| v.as_str()).unwrap_or("");
                let outcome = match candidate_id {
                    Some(id) => crate::hire::ask_candidate_flow(folder, hand, id, question, settings, cancel.clone()).await,
                    None => Err("ask_candidate needs the candidate id and a question.".to_string()),
                };
                match outcome {
                    Ok(answer) => {
                        let label = candidate_id.map(|i| i.to_string()).unwrap_or_else(|| "?".to_string());
                        (format!("Candidate #{label} answered: {answer}"), summarize_tool("ask_candidate", &args, &answer), true)
                    }
                    Err(error) => {
                        if error.contains("could not answer") || error.contains("model did not answer") {
                            if group {
                                sink(ChatEvent::TurnEnd {
                                    request_id: request_id.to_string(),
                                    hand_id: hand.id,
                                });
                                sink(ChatEvent::Refresh);
                                return TurnOutcome::failure();
                            }
                            post_model_failed(folder, channel, hand, request_id, sink);
                            return TurnOutcome { stopped: false, errored: true, failed: true, skipped: false, reply: None };
                        }
                        (
                            format!("Tool ask_candidate failed. Reason: {error}. Fix the question and try once more. If it fails again, stop and tell the owner this reason in one plain line."),
                            format!("ask_candidate failed: {error}"),
                            false,
                        )
                    }
                }
            } else {
                let page_tool = matches!(call.function.name.as_str(), "open_page" | "read_page");
                let result = if page_tool {
                    match driver {
                        Some(shared) => {
                            let guard = shared.lock().map_err(|_| "The page browser is busy.".to_string());
                            match guard {
                                Ok(mut guard) => with_db(folder, |conn| {
                                    crate::tools::dispatch_tool_with_driver(conn, hand, &call.function.name, &args, channel, Some(&mut **guard))
                                }),
                                Err(e) => Err(e),
                            }
                        }
                        None => with_db(folder, |conn| dispatch_tool_at(conn, hand, &call.function.name, &args, channel)),
                    }
                } else {
                    with_db(folder, |conn| dispatch_tool_at(conn, hand, &call.function.name, &args, channel))
                };
                match result {
                    Ok(text) => {
                        let summary = summarize_tool(&call.function.name, &args, &text);
                        (text, summary, true)
                    }
                    Err(error) if error.starts_with("SITE_BLOCKED:") => {
                        let body = error.trim_start_matches("SITE_BLOCKED:");
                        let (host, url) = body.split_once("::").unwrap_or((body, ""));
                        let ask = site_ask_line(hand, host);
                        let summary = format!("asked the owner to allow {host}");
                        let chip = ToolAction {
                            kind: "note".to_string(),
                            id: None,
                            label: summary.clone(),
                        };
                        sink(ChatEvent::SiteRequest {
                            request_id: request_id.to_string(),
                            hand_id: hand.id,
                            hand_name: hand.name.clone(),
                            host: host.to_string(),
                            url: url.to_string(),
                            channel: channel.to_string(),
                        });
                        sink(ChatEvent::Tool {
                            request_id: request_id.to_string(),
                            hand_name: hand.name.clone(),
                            summary,
                            label: chip.label.clone(),
                            kind: chip.kind.clone(),
                            target_id: None,
                        });
                        match with_db(folder, |conn| {
                            insert_message_with_tools(
                                conn,
                                channel,
                                "hand",
                                &hand.name,
                                Some(hand.id),
                                &ask,
                                &[chip],
                            )
                        }) {
                            Ok(message) => {
                                gate.prior.lock().unwrap().push((hand.id, ask.clone()));
                                sink(ChatEvent::Message {
                                    request_id: request_id.to_string(),
                                    message,
                                });
                                sink(ChatEvent::TurnEnd {
                                    request_id: request_id.to_string(),
                                    hand_id: hand.id,
                                });
                                sink(ChatEvent::Refresh);
                                return TurnOutcome {
                                    stopped: false,
                                    errored: false,
                                    failed: false,
                                    skipped: false,
                                    reply: Some(ask),
                                };
                            }
                            Err(error) => {
                                sink(ChatEvent::Error {
                                    request_id: request_id.to_string(),
                                    message: error,
                                });
                                sink(ChatEvent::TurnEnd {
                                    request_id: request_id.to_string(),
                                    hand_id: hand.id,
                                });
                                sink(ChatEvent::Refresh);
                                return TurnOutcome {
                                    stopped: false,
                                    errored: true,
                                    failed: true,
                                    skipped: false,
                                    reply: None,
                                };
                            }
                        }
                    }
                    Err(error) => (
                        format!(
                            "Tool {} failed. Reason: {error}. Fix the arguments and try once more. If it fails again, stop and tell the owner this reason in one plain line.",
                            call.function.name
                        ),
                        format!("{} failed: {error}", call.function.name),
                        false,
                    ),
                }
            };
            if !ok && !content.contains("The owner sees an Allow button in chat now") {
                done_summaries.push(summary.clone());
            }
            if ok {
                made_tool_call = true;
                done_summaries.push(summary.clone());
                if matches!(call.function.name.as_str(), "write_my_file" | "edit_my_file") {
                    if let Some(path) = resolved_written_path(folder, hand, &args) {
                        if !written_paths.contains(&path) {
                            written_paths.push(path);
                        }
                    }
                }
            }
            if ok && (call.function.name == "move_job" || call.function.name == "add_job") {
                worked = true;
            }
            let site_blocked = !ok && content.contains("The owner sees an Allow button in chat now");
            if !ok && !site_blocked {
                let count = failed_tools.entry(call.function.name.clone()).or_insert(0);
                *count += 1;
                if *count >= 2 {
                    messages.push(WireMessage::user(format!(
                        "System: the {} tool has failed twice this turn. Do not call it again now. Tell the owner the reason in one plain line, or ask for what you need.",
                        call.function.name
                    )));
                }
            }
            let chip = if site_blocked {
                ToolAction { kind: "note".to_string(), id: None, label: summary.clone() }
            } else {
                crate::tools::tool_chip(&call.function.name, &args, &content, ok)
            };
            tool_actions.push(chip.clone());
            sink(ChatEvent::Tool {
                request_id: request_id.to_string(),
                hand_name: hand.name.clone(),
                summary,
                label: chip.label,
                kind: chip.kind,
                target_id: chip.id,
            });
            messages.push(WireMessage::tool(call.id.clone(), content));
        }
        sink(ChatEvent::Refresh);
        if round + 1 == max_rounds {
            hit_round_limit = true;
        }
    }

    if cancel.is_cancelled() {
        let trimmed = full_text.trim();
        let mut partial = None;
        if !trimmed.is_empty() {
            if let Ok(message) = with_db(folder, |conn| {
                insert_message_with_tools(conn, channel, "hand", &hand.name, Some(hand.id), trimmed, &tool_actions)
            }) {
                partial = Some(trimmed.to_string());
                sink(ChatEvent::Message {
                    request_id: request_id.to_string(),
                    message,
                });
            }
        }
        sink(ChatEvent::TurnEnd {
            request_id: request_id.to_string(),
            hand_id: hand.id,
        });
        sink(ChatEvent::Refresh);
        return TurnOutcome {
            stopped: true,
            errored: false,
            failed: false,
            skipped: false,
            reply: partial,
        };
    }

    let mut trimmed = full_text.trim().to_string();
    let mut force_post = false;
    if hit_round_limit || trimmed.is_empty() {
        let line = turn_fallback_line(folder, hand, &done_summaries, &written_paths, hit_round_limit);
        if trimmed.is_empty() {
            trimmed = line;
        } else {
            trimmed = format!("{}\n{}", trimmed.trim_end(), line);
        }
        force_post = true;
    }
    if !written_paths.is_empty() {
        let normalized = trimmed.replace('\\', "/");
        let missing: Vec<String> = written_paths
            .iter()
            .filter(|path| !normalized.contains(path.replace('\\', "/").as_str()))
            .cloned()
            .collect();
        if !missing.is_empty() {
            let label = if missing.len() == 1 { "File" } else { "Files" };
            trimmed = format!("{}\n{label}: {}", trimmed.trim_end(), missing.join(", "));
        }
        // A turn that wrote files always posts, with the real path included.
        force_post = true;
    }
    let mut accepted = if force_post { Some(trimmed.clone()) } else { accept_reply(folder, hand, &trimmed, gate) };
    if accepted.is_none() && made_tool_call {
        let line = turn_fallback_line(folder, hand, &done_summaries, &written_paths, hit_round_limit);
        let with_path = if written_paths.is_empty() {
            line
        } else {
            format!("{line}\nFile: {}", written_paths.join(", "))
        };
        accepted = Some(with_path);
    }
    let Some(mut final_text) = accepted else {
        sink(ChatEvent::TurnEnd {
            request_id: request_id.to_string(),
            hand_id: hand.id,
        });
        sink(ChatEvent::Refresh);
        return TurnOutcome {
            stopped: false,
            errored: false,
            failed: false,
            skipped: true,
            reply: None,
        };
    };
    // A hand whose machine is off must say so in plain words and say how to
    // fix it, even when the model leaves that part out.
    if let Some(off_line) = machine_off_fallback(folder, hand) {
        let lower = final_text.to_lowercase();
        let has_fix = lower.contains("owner")
            || lower.contains("turn it on")
            || lower.contains("turn on")
            || (lower.contains("turn") && lower.contains(" on"));
        if !has_fix {
            final_text = format!("{} {}", final_text.trim_end(), off_line);
        }
    }
    match with_db(folder, |conn| {
        insert_message_with_tools(conn, channel, "hand", &hand.name, Some(hand.id), &final_text, &tool_actions)
    }) {
        Ok(message) => {
            record_asks_from_reply(folder, hand, &final_text);
            gate.prior.lock().unwrap().push((hand.id, final_text.clone()));
            sink(ChatEvent::Message {
                request_id: request_id.to_string(),
                message,
            });
        }
        Err(error) => {
            sink(ChatEvent::Error {
                request_id: request_id.to_string(),
                message: error,
            });
        }
    }
    sink(ChatEvent::TurnEnd {
        request_id: request_id.to_string(),
        hand_id: hand.id,
    });
    sink(ChatEvent::Refresh);
    TurnOutcome {
        stopped: false,
        errored,
        failed: false,
        skipped: false,
        reply: Some(final_text),
    }
}

struct TaskResult {
    hand_id: i64,
    outcome: TurnOutcome,
}

fn channel_lock(folder: &Path, channel: &str) -> Arc<tokio::sync::Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>> = OnceLock::new();
    let map = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let key = format!("{}::{}", folder.to_string_lossy(), channel);
    let mut guard = map.lock().unwrap();
    guard
        .entry(key)
        .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
        .clone()
}

/// Send a message from the owner into a channel and stream the answer from the
/// right hand (or hands). Every event goes to `sink`; the model is never faked.
pub async fn send_message(
    folder: PathBuf,
    channel: String,
    text: String,
    request_id: String,
    sink: EventSink,
    cancel: CancellationToken,
) {
    send_message_with_recipients(folder, channel, text, request_id, sink, cancel, None).await;
}

/// A browser driver shared with the chat turn so open_page and read_page use
/// the real page surface.
pub type SharedBrowser = std::sync::Arc<std::sync::Mutex<Box<dyn crate::playbooks::BrowserDriver>>>;

/// Same as send_message, with the explicit hands picked in the composer.
pub async fn send_message_with_recipients(
    folder: PathBuf,
    channel: String,
    text: String,
    request_id: String,
    sink: EventSink,
    cancel: CancellationToken,
    recipients: Option<Vec<i64>>,
) {
    send_message_with_driver(folder, channel, text, request_id, sink, cancel, recipients, None).await;
}

/// Same as send_message_with_recipients, with an optional browser driver for
/// the hand's own page tools.
#[allow(clippy::too_many_arguments)]
pub async fn send_message_with_driver(
    folder: PathBuf,
    channel: String,
    text: String,
    request_id: String,
    sink: EventSink,
    cancel: CancellationToken,
    recipients: Option<Vec<i64>>,
    driver: Option<SharedBrowser>,
) {
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    let saved = with_db(&folder, |conn| {
        let author = crate::db::owner_display_name(&folder);
        insert_message(conn, &channel, "user", &author, None, &text)
    });
    let teck_message_id = match saved {
        Ok(message) => {
            let id = message.id;
            sink(ChatEvent::Message {
                request_id: request_id.clone(),
                message,
            });
            id
        }
        Err(error) => {
            sink(ChatEvent::Error {
                request_id: request_id.clone(),
                message: error,
            });
            sink(ChatEvent::Done { request_id });
            return;
        }
    };

    let setup = with_db(&folder, |conn| {
        Ok::<_, String>((list_hands(conn)?, load_settings(conn)?))
    });
    let hands = match setup {
        Ok((hands, _settings)) => hands,
        Err(error) => {
            sink(ChatEvent::Error {
                request_id: request_id.clone(),
                message: error,
            });
            sink(ChatEvent::Done { request_id });
            return;
        }
    };

    let responders = pick_responders_with(&hands, &channel, &text, recipients.as_deref());
    if responders.is_empty() {
        let message = if channel.starts_with("dm-") {
            "This direct chat is between two hands. The owner can read it but not post in it.".to_string()
        } else if channel.starts_with("hand-") {
            "That direct chat has no hand behind it anymore.".to_string()
        } else if hands.is_empty() {
            "No hands yet. Hire your first hand, then ask again.".to_string()
        } else {
            "That channel has no hand behind it anymore.".to_string()
        };
        sink(ChatEvent::Error {
            request_id: request_id.clone(),
            message,
        });
        sink(ChatEvent::Done { request_id });
        return;
    }

    // One turn at a time per channel. A message sent while a hand is talking
    // is saved at once and read by that running turn; this request then waits
    // here and skips a second answer if the running turn already handled it.
    let lock = channel_lock(&folder, &channel);
    let _turn_guard = lock.lock().await;
    if with_db(&folder, |conn| message_handled_conn(conn, teck_message_id)).unwrap_or(true) {
        sink(ChatEvent::Done { request_id });
        return;
    }

    let group = responders.len() > 1;
    let board_mode = wants_board_work(&text);
    let instruction_mode = board_mode || looks_like_instruction(&text);
    let hire_command = instruction_mode && wants_hire_command(&text);
    let recent_openings: Vec<String> = if group {
        with_db(&folder, |conn| {
            let all = list_messages(conn)?;
            let mut recent: Vec<Message> = all.into_iter().filter(|m| m.channel == channel && m.role == "hand").collect();
            if recent.len() > 6 {
                recent = recent.split_off(recent.len() - 6);
            }
            Ok(recent
                .into_iter()
                .map(|m| opening_key(&m.content))
                .filter(|o| o.split(' ').count() >= 4)
                .collect::<Vec<_>>())
        })
        .unwrap_or_default()
    } else {
        Vec::new()
    };
    let gate = Arc::new(TurnGate {
        owner_text: text.clone(),
        group,
        instruction_mode,
        prior: Mutex::new(Vec::new()),
        recent_openings: Mutex::new(recent_openings),
    });
    let slow_after = slow_thinking_after();
    let budget = hand_budget();
    let (done_tx, mut done_rx) = tokio::sync::mpsc::unbounded_channel::<TaskResult>();
    let mut pending: VecDeque<(Hand, bool)> = responders
        .iter()
        .cloned()
        .enumerate()
        .map(|(i, h)| {
            let wrap = group && h.position == "chief-of-staff" && i + 1 == responders.len();
            (h, wrap)
        })
        .collect();
    let mut posted = 0usize;
    let mut started_any = false;
    let mut in_flight = 0usize;
    let mut start_next = true;
    let mut stopped = false;
    let mut fatal = false;
    let mut last_start = tokio::time::Instant::now();
    loop {
        if start_next {
            start_next = false;
            if cancel.is_cancelled() {
                stopped = true;
                pending.clear();
            }
            if !stopped && !fatal && !pending.is_empty() {
                if posted >= MAX_HAND_REPLIES {
                    pending.clear();
                } else if started_any {
                    // A new owner message stops the queue for this room.
                    if let Ok(latest) = with_db(&folder, |conn| latest_user_message_id(conn, &channel)) {
                        if latest > teck_message_id {
                            pending.clear();
                        }
                    }
                }
            }
            if !stopped && !fatal && !pending.is_empty() {
                // Re-read settings before each hand: other tabs or hires may have changed them.
                let settings = match with_db(&folder, load_settings) {
                    Ok(s) => s,
                    Err(error) => {
                        sink(ChatEvent::Error { request_id: request_id.clone(), message: error });
                        fatal = true;
                        pending.clear();
                        Settings::default()
                    }
                };
                if !fatal && settings.api_key.trim().is_empty() && !is_local_endpoint(&settings.base_url) {
                    sink(ChatEvent::Error {
                        request_id: request_id.clone(),
                        message: "No API key yet. Open Settings, paste your key and press Save.".to_string(),
                    });
                    fatal = true;
                    pending.clear();
                } else if !fatal && settings.spend_cap_usd <= 0.0 {
                    sink(ChatEvent::Error {
                        request_id: request_id.clone(),
                        message: "No spend cap is set. Add one in Settings before the team makes calls.".to_string(),
                    });
                    fatal = true;
                    pending.clear();
                } else if !fatal && settings.spent_usd >= settings.spend_cap_usd {
                    sink(ChatEvent::Error {
                        request_id: request_id.clone(),
                        message: format!(
                            "Spend cap reached: ${:.2} of ${:.2}. Raise the cap in Settings to keep going.",
                            settings.spent_usd, settings.spend_cap_usd
                        ),
                    });
                    fatal = true;
                    pending.clear();
                }
                if !fatal {
                    let (hand, wrap_up) = pending.pop_front().unwrap();
                    {
                        started_any = true;
                        in_flight += 1;
                        let (start_tx, start_rx) = tokio::sync::oneshot::channel::<()>();
                        let spawn_folder = folder.clone();
                        let spawn_channel = channel.clone();
                        let spawn_request = request_id.clone();
                        let spawn_sink = sink.clone();
                        let spawn_cancel = cancel.clone();
                        let spawn_hands = hands.clone();
                        let spawn_gate = gate.clone();
                        let spawn_tx = done_tx.clone();
                        let spawn_owner = text.clone();
                        let spawn_hand = hand.clone();
                        let spawn_driver = driver.clone();
                        tokio::spawn(async move {
                            let _ = start_rx.await;
                            let slow_sink = spawn_sink.clone();
                            let slow_request = spawn_request.clone();
                            let slow_id = spawn_hand.id;
                            let slow_name = spawn_hand.name.clone();
                            let slow_timer = tokio::spawn(async move {
                                tokio::time::sleep(slow_after).await;
                                slow_sink(ChatEvent::StillThinking {
                                    request_id: slow_request,
                                    hand_id: slow_id,
                                    hand_name: slow_name,
                                });
                            });
                            let mut outcome = match tokio::time::timeout(
                                budget,
                                run_hand_turn(
                                    &spawn_folder,
                                    &spawn_hand,
                                    &spawn_channel,
                                    &spawn_request,
                                    &spawn_sink,
                                    &spawn_cancel,
                                    &settings,
                                    &spawn_hands,
                                    board_mode,
                                    instruction_mode,
                                    hire_command,
                                    &spawn_owner,
                                    &spawn_gate,
                                    group,
                                    wrap_up,
                                    &spawn_driver,
                                ),
                            )
                            .await
                            {
                                Ok(o) => o,
                                Err(_) => {
                                    spawn_sink(ChatEvent::TurnEnd {
                                        request_id: spawn_request.clone(),
                                        hand_id: spawn_hand.id,
                                    });
                                    spawn_sink(ChatEvent::Refresh);
                                    TurnOutcome::failure()
                                }
                            };
                            if outcome.failed && group && !spawn_cancel.is_cancelled() {
                                // One retry before this hand gives up.
                                outcome = match tokio::time::timeout(
                                    budget,
                                    run_hand_turn(
                                        &spawn_folder,
                                        &spawn_hand,
                                        &spawn_channel,
                                        &spawn_request,
                                        &spawn_sink,
                                        &spawn_cancel,
                                        &settings,
                                        &spawn_hands,
                                        board_mode,
                                        instruction_mode,
                                        hire_command,
                                        &spawn_owner,
                                        &spawn_gate,
                                        group,
                                        wrap_up,
                                        &spawn_driver,
                                    ),
                                )
                                .await
                                {
                                    Ok(o) => o,
                                    Err(_) => {
                                        spawn_sink(ChatEvent::TurnEnd {
                                            request_id: spawn_request.clone(),
                                            hand_id: spawn_hand.id,
                                        });
                                        spawn_sink(ChatEvent::Refresh);
                                        TurnOutcome::failure()
                                    }
                                };
                            }
                            slow_timer.abort();
                            if outcome.failed && group {
                                // One plain line in the hand's own voice; the room carries on.
                                let line = voice_failure_line(&spawn_hand);
                                if let Ok(message) = with_db(&spawn_folder, |conn| {
                                    insert_message(conn, &spawn_channel, "hand", &spawn_hand.name, Some(spawn_hand.id), &line)
                                }) {
                                    spawn_sink(ChatEvent::Message {
                                        request_id: spawn_request.clone(),
                                        message,
                                    });
                                }
                                spawn_sink(ChatEvent::Refresh);
                            }
                            let _ = spawn_tx.send(TaskResult { hand_id: spawn_hand.id, outcome });
                        });
                        let _ = start_tx.send(());
                        last_start = tokio::time::Instant::now();
                    }
                }
            }
            if in_flight == 0 && (pending.is_empty() || stopped || fatal) {
                break;
            }
        }
        if in_flight == 0 {
            if pending.is_empty() || stopped || fatal {
                break;
            }
            start_next = true;
            continue;
        }
        let can_advance = !pending.is_empty() && !stopped && !fatal && posted < MAX_HAND_REPLIES;
        tokio::select! {
            maybe = done_rx.recv() => {
                let Some(result) = maybe else { break; };
                in_flight -= 1;
                if result.outcome.stopped {
                    stopped = true;
                    pending.clear();
                }
                if let Some(reply) = &result.outcome.reply {
                    posted += 1;
                    if channel == "general" {
                        for m in mentioned_hands(&hands, reply) {
                            if m.id == result.hand_id || pending.iter().any(|(h, _)| h.id == m.id) {
                                continue;
                            }
                            pending.push_back((m, false));
                        }
                    }
                }
                start_next = true;
            }
            _ = tokio::time::sleep_until(last_start + slow_after), if can_advance => {
                // The current hand is slow: its timer already showed "still thinking".
                // Start the next hand so the room does not wait in silence.
                start_next = true;
            }
        }
    }
    if stopped {
        sink(ChatEvent::Stopped { request_id: request_id.clone() });
    }
    sink(ChatEvent::Done { request_id });
}

/// Convenience for the UI: which tools does a hand have (used by tests and tooling).
pub fn hand_tool_names(hand: &Hand) -> Vec<String> {
    crate::db::effective_tools(&hand.position)
        .into_iter()
        .filter(|t| hand_allows_tool(hand, t))
        .collect()
}
