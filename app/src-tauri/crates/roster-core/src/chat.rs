use std::collections::{BTreeMap, HashMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::db::{
    consume_notifications_conn, get_channel, hand_allows_tool, insert_message, insert_message_with_tools,
    latest_message_id_conn, latest_user_message_id, list_hands, list_jobs, list_messages, list_rules, load_settings, mark_owner_messages_handled_through_conn,
    message_handled_conn, open_db, record_usage_conn, take_unhandled_owner_messages_conn,
};
use crate::models::{ChatEvent, Company, Hand, Job, Message, Settings, ToolAction};
use crate::provider::{ChatProvider, ChatRequest, OpenAiCompat, ProviderEvent, ToolCall, WireMessage};
use crate::tools::{dispatch_tool_at, summarize_tool};

pub type EventSink = Arc<dyn Fn(ChatEvent) + Send + Sync>;

const MAX_TOOL_ROUNDS: usize = 6;
/// Most hand replies one owner message can start in # general.
pub const MAX_HAND_REPLIES: usize = 4;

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
    let had_mention = lower.starts_with('@');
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
        picked = ordered_team(hands);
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
    let (company, rules, jobs, incidents) = with_db(folder, |conn| {
        let company = crate::db::load_state_conn(conn, folder).map(|s| s.company)?;
        let rules = list_rules(conn)?;
        let jobs = list_jobs(conn)?;
        let incidents = crate::db::list_incidents(conn)?;
        Ok::<_, String>((company, rules, jobs, incidents))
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
        )
    });

    let company_name = if company.name.trim().is_empty() { "this company" } else { company.name.trim() };
    let owner_name = neutral(company.owner_name.trim());
    let live_tools = crate::db::effective_tools(&hand.position);
    let mut out = String::new();

    // One short identity block.
    out.push_str(&format!(
        "You are {}, the {} at {}, a bot called a hand living inside the Roster desktop app on the owner's computer. You report to the owner. You live in this app. You have no internet, no email, no phone and no ability to recruit humans. Never invent a service, recipient, number or website.\n\n",
        hand.name,
        hand.title,
        company_name
    ));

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

    // Tools: generated from the live list for the role, one line each.
    out.push_str("Tools:\n");
    for name in &live_tools {
        if let Some(line) = crate::tools::tool_line(name) {
            out.push_str(&format!("- {name}: {line}\n"));
        }
    }
    out.push_str("\n");

    // How to act: six short bullets, no rule repeated later.
    out.push_str("How to act:\n");
    out.push_str("- A job on the board is the green light: create, move and finish jobs without approval. Act first, then report in two or three plain lines.\n");
    out.push_str("- Read the board first with list_board or search_board. Never add a job that already exists; update the existing job instead.\n");
    out.push_str("- Work the jobs you own: move_job open -> doing -> done, and put the real deliverable in the job detail.\n");
    out.push_str("- Hands divide work by role: assign_job or edit_job owner to the hand whose role owns it, and tell the owner in one line. Only jobs the owner says are their own stay with them.\n");
    out.push_str("- Never claim an email, message, post or payment was sent or went out. There is no email or internet here. Put anything that would leave the app in request_approval; nothing is sent until the owner approves.\n");
    out.push_str("- A card shows the owner your exact words, and the owner can edit them before deciding; the edited text is the final one. Only a real card that the owner approved counts as a decision: a draft, a plan or a chat line is not approval.\n");
    out.push_str("- Keep your role's real records in your own role record tools, not only in chat. Read them before you act, never invent a record, and never touch another role's records.\n");
    out.push_str("- Reply in plain text; never print tool arguments, JSON or code. Keep team talk to one or two sentences. Use report_incident only for a real broken rule with consequences, in one short line, and never spiral into apologies.\n\n");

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
    out.push_str("- Custom roles are allowed: open_candidate takes a title, dept, duties, tone and tools (for example Developer, QA or Designer). The six built-in positions (chief-of-staff, sales, finance, support, ops, marketing) are quick picks, not a limit.\n");
    out.push_str("- Interview the candidate with ask_candidate, then propose_hire. With a Chief of Staff, other hands' proposals wait in # general for the Chief of Staff to endorse_hire; with no Chief of Staff the card goes straight to the owner. The card says when the Chief of Staff agreed. One card, one yes. A bot is a bot here, never a human hire.\n");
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

    // Handbook.
    out.push_str("Company handbook (rules you must follow):\n");
    if rules.is_empty() {
        out.push_str("- (no rules yet)\n");
    }
    for rule in &rules {
        out.push_str(&format!("- [#{}] {}\n", rule.id, neutral(&rule.text)));
    }
    out.push_str("\n");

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

struct TurnOutcome {
    stopped: bool,
    errored: bool,
    reply: Option<String>,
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
            list.extend(history);
            list
        }
        Err(error) => {
            sink(ChatEvent::Error {
                request_id: request_id.to_string(),
                message: error,
            });
            return TurnOutcome {
                stopped: false,
                errored: true,
                reply: None,
            };
        }
    };

    sink(ChatEvent::TurnStart {
        request_id: request_id.to_string(),
        hand_id: hand.id,
        hand_name: hand.name.clone(),
    });

    let mut full_text = String::new();
    let errored = false;

    for round in 0..MAX_TOOL_ROUNDS {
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
            // A timeout or provider error becomes one plain line in the channel;
            // no hand is left spinning on "thinking".
            post_model_failed(folder, channel, hand, request_id, sink);
            return TurnOutcome {
                stopped: false,
                errored: true,
                reply: None,
            };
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
            if instruction_mode && !nudged && !made_tool_call && round + 1 < MAX_TOOL_ROUNDS {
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
            if round + 1 < MAX_TOOL_ROUNDS {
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
                            post_model_failed(folder, channel, hand, request_id, sink);
                            return TurnOutcome {
                                stopped: false,
                                errored: true,
                                reply: None,
                            };
                        }
                        (
                            format!("Tool ask_candidate failed. Reason: {error}. Fix the question and try once more. If it fails again, stop and tell the owner this reason in one plain line."),
                            format!("ask_candidate failed: {error}"),
                            false,
                        )
                    }
                }
            } else {
                let result = with_db(folder, |conn| dispatch_tool_at(conn, hand, &call.function.name, &args, channel));
                match result {
                    Ok(text) => {
                        let summary = summarize_tool(&call.function.name, &args, &text);
                        (text, summary, true)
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
            if ok {
                made_tool_call = true;
            }
            if ok && (call.function.name == "move_job" || call.function.name == "add_job") {
                worked = true;
            }
            if !ok {
                let count = failed_tools.entry(call.function.name.clone()).or_insert(0);
                *count += 1;
                if *count >= 2 {
                    messages.push(WireMessage::user(format!(
                        "System: the {} tool has failed twice this turn. Do not call it again now. Tell the owner the reason in one plain line, or ask for what you need.",
                        call.function.name
                    )));
                }
            }
            let chip = crate::tools::tool_chip(&call.function.name, &args, &content, ok);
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
            reply: partial,
        };
    }

    let trimmed = full_text.trim().to_string();
    if trimmed.is_empty() {
        sink(ChatEvent::TurnEnd {
            request_id: request_id.to_string(),
            hand_id: hand.id,
        });
        sink(ChatEvent::Refresh);
        sink(ChatEvent::Error {
            request_id: request_id.to_string(),
            message: "The model returned an empty reply. Try again, or check the model name in Settings."
                .to_string(),
        });
        return TurnOutcome {
            stopped: false,
            errored: true,
            reply: None,
        };
    }
    match with_db(folder, |conn| {
        insert_message_with_tools(conn, channel, "hand", &hand.name, Some(hand.id), &trimmed, &tool_actions)
    }) {
        Ok(message) => sink(ChatEvent::Message {
            request_id: request_id.to_string(),
            message,
        }),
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
        reply: Some(trimmed),
    }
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

    let board_mode = wants_board_work(&text);
    let instruction_mode = board_mode || looks_like_instruction(&text);
    let hire_command = instruction_mode && wants_hire_command(&text);
    let mut stopped = false;
    // A real room: initial responders answer in turn, and a reply that names
    // another hand gives that hand a turn too, up to the cap.
    let mut queue: VecDeque<i64> = responders.iter().map(|h| h.id).collect();
    let mut replies = 0usize;
    let mut consecutive_self: Option<i64> = None;
    while let Some(next_id) = queue.pop_front() {
        if cancel.is_cancelled() {
            stopped = true;
            break;
        }
        if replies >= MAX_HAND_REPLIES {
            break;
        }
        if replies > 0 {
            // The owner sent something new while the team was talking: stop this chain.
            if let Ok(latest) = with_db(&folder, |conn| latest_user_message_id(conn, &channel)) {
                if latest > teck_message_id {
                    break;
                }
            }
        }
        let Some(hand) = hands.iter().find(|h| h.id == next_id).cloned() else {
            continue;
        };
        // Re-read settings before each hand: other tabs or hires may have changed them.
        let settings = match with_db(&folder, load_settings) {
            Ok(s) => s,
            Err(error) => {
                sink(ChatEvent::Error {
                    request_id: request_id.clone(),
                    message: error,
                });
                break;
            }
        };
        if settings.api_key.trim().is_empty() && !is_local_endpoint(&settings.base_url) {
            sink(ChatEvent::Error {
                request_id: request_id.clone(),
                message: "No API key yet. Open Settings, paste your key and press Save.".to_string(),
            });
            break;
        }
        if settings.spend_cap_usd <= 0.0 {
            sink(ChatEvent::Error {
                request_id: request_id.clone(),
                message: "No spend cap is set. Add one in Settings before the team makes calls.".to_string(),
            });
            break;
        }
        if settings.spent_usd >= settings.spend_cap_usd {
            sink(ChatEvent::Error {
                request_id: request_id.clone(),
                message: format!(
                    "Spend cap reached: ${:.2} of ${:.2}. Raise the cap in Settings to keep going.",
                    settings.spent_usd, settings.spend_cap_usd
                ),
            });
            break;
        }
        let outcome = run_hand_turn(
            &folder,
            &hand,
            &channel,
            &request_id,
            &sink,
            &cancel,
            &settings,
            &hands,
            board_mode,
            instruction_mode,
            hire_command,
        )
        .await;
        if outcome.stopped {
            stopped = true;
            break;
        }
        if outcome.errored {
            break;
        }
        replies += 1;
        if channel != "general" {
            break;
        }
        let Some(reply) = outcome.reply else {
            break;
        };
        let mentions = mentioned_hands(&hands, &reply);
        let names_self = mentions.iter().any(|m| m.id == hand.id);
        if names_self {
            // A hand that names itself twice in a row stops the chain.
            if consecutive_self == Some(hand.id) {
                break;
            }
            consecutive_self = Some(hand.id);
        } else {
            consecutive_self = None;
        }
        for m in mentions {
            if m.id == hand.id {
                continue;
            }
            if queue.iter().any(|id| *id == m.id) {
                continue;
            }
            queue.push_back(m.id);
        }
    }
    if stopped {
        sink(ChatEvent::Stopped {
            request_id: request_id.clone(),
        });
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
