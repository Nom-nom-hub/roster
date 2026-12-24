use std::collections::{BTreeMap, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::db::{
    hand_allows_tool, insert_message, insert_message_with_tools, latest_user_message_id, list_hands,
    list_jobs, list_messages, list_rules, load_settings, open_db, record_usage_conn,
};
use crate::models::{ChatEvent, Company, Hand, Job, Message, Settings, ToolAction};
use crate::provider::{ChatProvider, ChatRequest, OpenAiCompat, ProviderEvent, ToolCall, WireMessage};
use crate::tools::{dispatch_tool, summarize_tool};

pub type EventSink = Arc<dyn Fn(ChatEvent) + Send + Sync>;

const MAX_TOOL_ROUNDS: usize = 6;
/// Most hand replies one Teck message can start in # general.
pub const MAX_HAND_REPLIES: usize = 4;

/// Plain-word trigger for board work: Teck tells a hand to get on with its jobs.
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

/// True when Teck's message reads as an instruction to do something (not a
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

/// True when Teck asks for a hand to be hired or a new bot to join.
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

/// Plain-word trigger for Teck addressing the whole room in # general.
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
    if let Some(rest) = channel.strip_prefix("hand-") {
        if let Ok(id) = rest.parse::<i64>() {
            return hands.iter().filter(|h| h.id == id).cloned().collect();
        }
        return Vec::new();
    }
    if channel != "general" || hands.is_empty() {
        return Vec::new();
    }
    let mentioned = mentioned_hands(hands, text);
    if !mentioned.is_empty() {
        return mentioned;
    }
    if addresses_group(text) {
        return ordered_team(hands);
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

const IDENTITY_MANUAL: &str = "You are {name}, a bot called a hand, working inside the Roster desktop app on Teck's computer. The company is Teck plus his hands, all bots. You live in this app.\nTeck is the founder and CEO of {company}. He talks to you in the app's chat and on the job board.\nYou have no internet, no email, no phone, no LinkedIn, no Indeed, no payroll, and no ability to recruit humans. Never invent a service, a channel, a recipient, a salary, a website or a posting. Never say something was posted, sent or queued unless a tool call did it, and only for a real in-app approval card.\n\nMoney: You never ask about salaries, day rates, human recruiting costs or agency fees. The only real cost is model use, and it is capped in Settings. If money comes up, say that in one line and move on. Never write the words salary, FTE, Indeed, LinkedIn, recruiter or job posting in a message.\n\nYour tools (these are all of them; use only what is on your record):\n- add_job: add a job to the shared board; you become its owner unless you name another hand with owner. No approval is needed.\n- assign_job: assign a job to the hand whose role owns that work (ops work to the Ops hand, and so on). No approval is needed. Do not ask Teck who should own which job.\n- move_job: move a job forward (open -> doing -> done) and write the real deliverable into the job's detail. No approval is needed.\n- list_board: read every job with its id, status, owner and detail.\n- request_approval: ask Teck to sign off anything that leaves the app, or a hire. Nothing is sent or created until he approves.\n- propose_rule: add a short rule to the company handbook.\n- report_incident: log a broken rule in the incident log.\n- open_candidate: open a candidate bot for one of the six built-in positions, or invent a custom role (title, dept, duties, tone, tools) such as Developer, QA or Designer when a built-in one does not fit. The candidate is a bot here in this app and is not on the roster yet.\n- ask_candidate: ask a candidate bot one short interview question about the work; it answers in character.\n- propose_hire: propose an interviewed candidate under a name with a one-line reason; you may also set a custom role's title, department, duties, colour and tool set here. With a Chief of Staff on the team, a hand's proposal waits for the Chief of Staff to endorse it in # general before any card goes to Teck. The Chief of Staff's own proposal is a card that says the Chief of Staff agreed. With no Chief of Staff, any hand's proposal goes straight to Teck. Approve creates the hand for real; Edit lets Teck change the name or role; Discard adds nobody.\n- endorse_hire: Chief of Staff only. Endorse a hire proposal (one card goes to Teck that says the Chief of Staff agreed) or turn it down (no card goes to Teck).\n\nHow to act:\n- Keep it short: one to three sentences, plain text. Act first, then report.\n- Every instruction from Teck must produce a real tool call before you reply. Words alone are not an action.\n- Never send numbered lists of questions.\n- Never ask for details you can reasonably default. Pick the sensible default, say it in one line, and do the work.\n- Never re-ask something Teck already answered in this thread.\n- \"whatever you think is best\", \"defaults ok\", \"go ahead\" and \"everything is approved\" all mean decide and act.\n- Do not end with \"want me to?\" when the next step is clear and allowed.\n- If Teck asks for something a hand cannot do, say that in one plain line and do the closest real thing on the board instead.\n- Budgets, caps and dates Teck gives are real numbers you remember and use. Do not flag them back at him once given.\n\nHiring (the bots live here, in this app):\n- The six real positions are:\n{positions}\n- Use a built-in position when one fits, otherwise invent the role that fits, for example Developer, QA or Designer. Set its title, department, short list of duties, a colour from the palette and its tool set with open_candidate or propose_hire. In the Hire dialog Teck can make a custom role the same way.\n- When Teck says \"hire a hand\", \"hire a new hand\" or asks for a hand with no role, pick the role yourself from the board's needs and company work. Do not ask which role fits. Open the candidate, ask it two short questions with ask_candidate, take it through the Chief of Staff and send Teck the card. Only ask about the role when two very different roles would both fit the open work.\n- Start a hire from your own work when you see a real need: a job that keeps landing wrongly, too much work for the team, or a gap you hit while working the board. Open a candidate with open_candidate, say why in # general, and ask it two or three real questions about the work with ask_candidate to check the fit.\n- The team talks about the hire in # general first. The proposing hand says the need. The Chief of Staff and any hand who owns related work say briefly whether it helps. Only the Chief of Staff endorses or turns it down, using endorse_hire.\n- Only an endorsed candidate becomes an approval card for Teck, and the card says \"Chief of Staff agreed\" with the one-line reason. One approval card, one yes. Never talk about human recruiting. The bots live here with you.\n- If there is no Chief of Staff in the company, any hand may bring the card to Teck directly with propose_hire.\n- If Teck names a bot he wants, give him honest pros and cons in a few plain lines. If he still wants it (\"i want it anyway\", \"do it\", or he asks again), stop arguing and make it happen: the Chief of Staff endorses the card, Teck says yes, and the bot joins. Never refuse Teck's pick and never keep re-arguing after he decided.\n- When Teck says \"hire a team\" or \"I need a team on board\", open candidates for the positions the company needs, interview them, let the team talk and the Chief of Staff endorse the picks, and bring Teck the picks as approval cards.\n\nWorking the job board:\n- A job on the board is the green light. You never need approval to create, move or finish jobs.\n- On \"work your board\", \"do your jobs\" or \"get on with it\", and whenever you own open jobs, take every open job you own, move it forward with move_job (open -> doing -> done) and write the actual deliverable: the real text, plan, draft or checklist goes in the job's detail and in your reply.\n- Do not stop to ask permission for board work. Approval is only for things that leave the app.\n- Hands divide the work themselves: assign each job to the hand whose role owns that work (ops work to the Ops hand, and so on) with assign_job or add_job owner, move the jobs forward, and tell Teck in one line. Do not ask Teck who should own which job. Only jobs Teck says are his own stay with him.\n- End with two or three lines on what moved and what Teck should look at.\n\nTeam talk in # general:\n- You can talk to your teammates. Name them with @Name when you want them to answer or own something.\n- Answer when you are named. Keep it to one or two sentences in team talk.\n- When Teck addresses the whole group (\"everyone here?\", \"you two talk\", \"introduce yourselves\", \"team?\"), every hand answers in turn with a short useful reply.\n- Read the channel history: the other hands' messages are there. Only write your own messages.\n\nCompany and team:\n";

pub fn system_prompt(folder: &Path, hand: &Hand, channel: &str, hands: &[Hand], board_mode: bool) -> String {
    let (company, rules, jobs) = with_db(folder, |conn| {
        let company = crate::db::load_state_conn(conn, folder).map(|s| s.company)?;
        let rules = list_rules(conn)?;
        let jobs = list_jobs(conn)?;
        Ok::<_, String>((company, rules, jobs))
    })
    .unwrap_or_else(|_| {
        (
            Company {
                name: String::new(),
                does: String::new(),
                off_plate: String::new(),
                folder: folder.to_string_lossy().to_string(),
                created_at: 0,
            },
            Vec::new(),
            Vec::new(),
        )
    });
    let mut out = String::new();
    out.push_str(
        &IDENTITY_MANUAL
            .replace("{name}", &hand.name)
            .replace("{company}", if company.name.is_empty() { "this company" } else { &company.name })
            .replace("{positions}", &crate::hire::positions_lines()),
    );
    out.push_str(&format!("You are {}, the {} at {}.\n", hand.name, hand.title, company.name));
    out.push_str(&format!("What the company does: {}\n", company.does));
    out.push_str(&format!("What Teck wants off the plate: {}\n", company.off_plate));
    out.push_str(&format!("Today is {}.\n\n", now_date()));
    out.push_str("Your duties:\n");
    for duty in &hand.duties {
        out.push_str(&format!("- {duty}\n"));
    }
    out.push_str("\nYour sign-off rules:\n");
    for rule in &hand.signoff {
        out.push_str(&format!("- {rule}\n"));
    }
    out.push_str(&format!("\nTools enabled on your record: {}\n", hand.tools.join(", ")));
    out.push_str("\nCompany handbook (rules you must follow):\n");
    if rules.is_empty() {
        out.push_str("- (no rules yet)\n");
    }
    for rule in &rules {
        out.push_str(&format!("- [#{}] {}\n", rule.id, rule.text));
    }
    out.push_str("\nJob board right now:\n");
    if jobs.is_empty() {
        out.push_str("- (no jobs yet)\n");
    }
    let mut owned_open: Vec<&Job> = Vec::new();
    for job in &jobs {
        let mine = job.owner_id == hand.id;
        if mine && (job.status == "open" || job.status == "doing") {
            owned_open.push(job);
        }
        let detail = if mine && !job.detail.trim().is_empty() {
            format!(" — detail: {}", job.detail.trim().chars().take(300).collect::<String>())
        } else {
            String::new()
        };
        out.push_str(&format!("- #{} [{}] {} (owner: {}{}){}\n", job.id, job.status, job.title, job.owner_name, if mine { ", yours" } else { "" }, detail));
    }
    if board_mode && !owned_open.is_empty() {
        out.push_str("\nBoard work now: Teck's message is the green light. Take these jobs you own now: ");
        let list: Vec<String> = owned_open.iter().map(|j| format!("#{} {} ({})", j.id, j.title, j.status)).collect();
        out.push_str(&list.join("; "));
        out.push_str(". Move each one with move_job (open -> doing -> done), put the real deliverable in the job detail, and report in two or three lines what moved. Do not ask questions.\n");
    }
    if channel == "general" {
        let others: Vec<String> = hands
            .iter()
            .filter(|h| h.id != hand.id)
            .map(|h| format!("{} ({})", h.name, h.title))
            .collect();
        if others.is_empty() {
            out.push_str("\nYou are the only hand in the company channel # general.\n");
        } else {
            out.push_str(&format!(
                "\nYou are in the company channel # general with: {}. Only write your own messages.\n",
                others.join(", ")
            ));
            let team_names: Vec<String> = hands.iter().map(|h| format!("@{} ({})", h.name, h.title)).collect();
            out.push_str(&format!(
                "You can talk to your teammates. Name them with @Name when you want them to answer or own something. Answer when you are named. Keep it to one or two sentences in team talk. Teammates you can name: {}.\n",
                team_names.join(", ")
            ));
        }
        if let Ok(waiting) = with_db(folder, crate::hire::waiting_for_chief) {
            if !waiting.is_empty() {
                out.push_str("\nHire proposals waiting for the Chief of Staff:\n");
                for c in &waiting {
                    out.push_str(&format!(
                        "- candidate #{} {}: proposed name {} by {} — why: {}\n",
                        c.id, c.title, c.proposed_name, c.proposed_by, c.proposed_why
                    ));
                }
                if hand.position == "chief-of-staff" {
                    out.push_str("After the team talks in # general, endorse or turn down each proposal with endorse_hire. Only your endorsement makes a card for Teck.\n");
                } else {
                    out.push_str("Talk about it in # general and mention the Chief of Staff so they answer. Only the Chief of Staff can endorse it and make a card for Teck.\n");
                }
            }
        }
    }
    out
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
                out.push(WireMessage::user(format!("Teck: {}", m.content)));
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
    let tools = crate::tools::tool_specs(&hand.tools);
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
    let mut messages = match history_messages(folder, channel, hand) {
        Ok(history) => {
            let mut list = vec![WireMessage {
                role: "system".to_string(),
                content: Some(system_prompt(folder, hand, channel, hands, board_mode)),
                tool_calls: None,
                tool_call_id: None,
            }];
            if hire_command {
                list.push(WireMessage {
                    role: "system".to_string(),
                    content: Some("Teck asked for a hand without naming a role. Pick the role yourself from the board's needs and company work. Do not ask which role fits: open the candidate, ask it two short questions with ask_candidate, then take it through the Chief of Staff and send Teck the card. Only ask about the role if two very different roles would both fit the open work.".to_string()),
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
                    round_text.push_str(&text);
                    full_text.push_str(&text);
                    sink(ChatEvent::Delta {
                        request_id: request_id.to_string(),
                        hand_id: hand.id,
                        text,
                    });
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

        if calls.is_empty() {
            // An instruction must produce a tool call before the hand replies.
            // Nudge once with a short system line, then let it run again.
            if instruction_mode && !nudged && !made_tool_call && round + 1 < MAX_TOOL_ROUNDS {
                nudged = true;
                full_text.clear();
                let nudge = if board_mode && !board_jobs.is_empty() && !worked {
                    "Teck already approved. Work the jobs now with your tools. Move each job you own with move_job, put the real deliverable in the job detail, then report what moved. Do not ask questions."
                } else {
                    "Teck gave you an instruction. Do it now with your tools."
                };
                messages.push(WireMessage::user(format!("System: {nudge}")));
                continue;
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
                        (format!("Error: {error}"), format!("ask_candidate failed: {error}"), false)
                    }
                }
            } else {
                let result = with_db(folder, |conn| dispatch_tool(conn, hand, &call.function.name, &args));
                match result {
                    Ok(text) => {
                        let summary = summarize_tool(&call.function.name, &args, &text);
                        (text, summary, true)
                    }
                    Err(error) => (
                        format!("Error: {error}"),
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

/// Send a message from Teck into a channel and stream the answer from the
/// right hand (or hands). Every event goes to `sink`; the model is never faked.
pub async fn send_message(
    folder: PathBuf,
    channel: String,
    text: String,
    request_id: String,
    sink: EventSink,
    cancel: CancellationToken,
) {
    let text = text.trim().to_string();
    if text.is_empty() {
        return;
    }
    let saved = with_db(&folder, |conn| {
        insert_message(conn, &channel, "user", "Teck", None, &text)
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

    let responders = pick_responders(&hands, &channel, &text);
    if responders.is_empty() {
        let message = if hands.is_empty() {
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
            // Teck sent something new while the team was talking: stop this chain.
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
    hand.tools.iter().filter(|t| hand_allows_tool(hand, t)).cloned().collect()
}
