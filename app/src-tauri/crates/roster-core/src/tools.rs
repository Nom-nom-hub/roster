use rusqlite::Connection;
use serde_json::{json, Value};

use crate::db::{
    add_incident_conn, add_job_conn, add_rule_conn, assign_job_conn, get_job, hand_allows_tool,
    list_hands, list_jobs, list_rules, move_job_with_detail_conn, request_approval_conn,
};
use crate::models::{CustomRoleInput, Hand, ToolAction};

/// JSON schemas for the tools a hand is allowed to use. Only tools on the
/// hand's record are advertised to the model.
pub fn tool_specs(allowed: &[String]) -> Vec<Value> {
    let mut specs = Vec::new();
    for name in allowed {
        let spec = match name.as_str() {
            "add_job" => json!({
                "type": "function",
                "function": {
                    "name": "add_job",
                    "description": "Add a job to the shared job board. You become the owner unless you name another hand with owner (for example the Ops hand for ops work). Use this for work the team agrees on.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "title": { "type": "string", "description": "Short job title, 140 characters or fewer." },
                            "detail": { "type": "string", "description": "Optional detail about what done looks like." },
                            "owner": { "type": "string", "description": "Optional hand name or role to own the job. Leave empty to own it yourself." }
                        },
                        "required": ["title"]
                    }
                }
            }),
            "assign_job" => json!({
                "type": "function",
                "function": {
                    "name": "assign_job",
                    "description": "Assign a job on the shared board to the hand whose role owns that work (ops work to the Ops hand, and so on). No approval is needed. Do not ask Teck who should own which job; decide by role and tell him in one line.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "job": { "type": "string", "description": "The job id (for example 12) or the job title." },
                            "owner": { "type": "string", "description": "The hand's name, role or title (for example \"Jan\", \"Ops\" or \"Developer\")." }
                        },
                        "required": ["job", "owner"]
                    }
                }
            }),
            "move_job" => json!({
                "type": "function",
                "function": {
                    "name": "move_job",
                    "description": "Move a job on the shared board (open -> doing -> done) and, when you have it, write the real deliverable into the job's detail. No approval is needed for board work.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "job": { "type": "string", "description": "The job id (for example 12) or the job title." },
                            "status": { "type": "string", "enum": ["backlog", "open", "doing", "done"], "description": "The column to move the job to." },
                            "detail": { "type": "string", "description": "Optional: the real deliverable (the text, plan, draft or checklist) to store in the job's detail." }
                        },
                        "required": ["job", "status"]
                    }
                }
            }),
            "request_approval" => json!({
                "type": "function",
                "function": {
                    "name": "request_approval",
                    "description": "Ask Teck to sign off on anything that would leave the app: an email, a message to a customer, a payment or a post. Put the exact content in the request. Nothing is sent until Teck approves.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "kind": { "type": "string", "enum": ["email", "message", "payment", "post", "other"] },
                            "title": { "type": "string", "description": "Short title shown on the approval card." },
                            "recipient": { "type": "string", "description": "Who or what the content is for, if any." },
                            "content": { "type": "string", "description": "The exact content that will be sent or done once approved." }
                        },
                        "required": ["kind", "title", "content"]
                    }
                }
            }),
            "propose_rule" => json!({
                "type": "function",
                "function": {
                    "name": "propose_rule",
                    "description": "Add a short rule to the company handbook. Use when the team learns a rule that should be followed from now on.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "text": { "type": "string", "description": "The rule, 280 characters or fewer." }
                        },
                        "required": ["text"]
                    }
                }
            }),
            "report_incident" => json!({
                "type": "function",
                "function": {
                    "name": "report_incident",
                    "description": "Log an incident in the incident log when a handbook rule or sign-off rule is broken. Be honest and specific.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "rule_id": { "type": "integer", "description": "The id of the handbook rule that was broken, when known." },
                            "rule_text": { "type": "string", "description": "The rule text or a short name of the rule when the id is not known." },
                            "detail": { "type": "string", "description": "What happened, in one or two sentences." }
                        },
                        "required": ["detail"]
                    }
                }
            }),
            "list_board" => json!({
                "type": "function",
                "function": {
                    "name": "list_board",
                    "description": "Read the shared job board: every job with its id, status, owner and detail.",
                    "parameters": { "type": "object", "properties": {} }
                }
            }),
            "open_candidate" => json!({
                "type": "function",
                "function": {
                    "name": "open_candidate",
                    "description": "Open a candidate bot for a role in Roster. Use one of the six built-in positions (chief-of-staff, sales, finance, support, ops, marketing) when one fits, otherwise invent the role that fits (for example Developer, QA or Designer) by setting title, dept, duties, tone and tools. The candidate is a bot in this app, not a person, and is not on the roster yet.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "position": { "type": "string", "description": "A built-in position id (chief-of-staff, sales, finance, support, ops, marketing) or a custom role title such as Developer, QA or Designer." },
                            "reason": { "type": "string", "description": "Why the team needs this role, in one line." },
                            "title": { "type": "string", "description": "Custom role title, for example Developer, QA or Designer. Set this to make a custom role." },
                            "dept": { "type": "string", "description": "Custom role department, for example Engineering or Product." },
                            "duties": { "type": "array", "items": { "type": "string" }, "description": "A short list of 2 to 4 real duties for the custom role." },
                            "tone": { "type": "string", "enum": ["brown", "orange", "red", "green", "blue", "purple", "pink"], "description": "A colour from the Roster palette." },
                            "tools": { "type": "array", "items": { "type": "string", "enum": ["add_job", "move_job", "assign_job", "request_approval", "propose_rule", "report_incident", "list_board", "open_candidate", "ask_candidate", "propose_hire", "endorse_hire"] }, "description": "The tool set on the custom role's record. Leave empty for all tools." }
                        },
                        "required": ["reason"]
                    }
                }
            }),
            "ask_candidate" => json!({
                "type": "function",
                "function": {
                    "name": "ask_candidate",
                    "description": "Ask a candidate bot one short interview question about the real work. It answers in character from the position duties and the company context. Ask two or three real questions to check the fit.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "candidate": { "type": "integer", "description": "The candidate id returned by open_candidate." },
                            "question": { "type": "string", "description": "A short, real question about the work." }
                        },
                        "required": ["candidate", "question"]
                    }
                }
            }),
            "propose_hire" => json!({
                "type": "function",
                "function": {
                    "name": "propose_hire",
                    "description": "Propose an interviewed candidate for a hire under a name with a one-line reason. You may also set a custom role's title, dept, duties, tone and tools here. When the company has a Chief of Staff, any other hand's proposal waits for the Chief of Staff to endorse it in # general before a hire card goes to Teck. The Chief of Staff's own proposal goes straight to Teck as a card that says the Chief of Staff agreed. With no Chief of Staff, any hand's proposal goes straight to Teck. Approving a card creates the hand for real; Edit changes the name or role; Discard adds nobody.",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "candidate": { "type": "integer", "description": "The candidate id returned by open_candidate." },
                            "name": { "type": "string", "description": "The bot's name, 32 characters or fewer." },
                            "why": { "type": "string", "description": "One line on why this candidate fits." },
                            "position": { "type": "string", "description": "Optional custom role title or built-in position id to set or refine the role." },
                            "title": { "type": "string", "description": "Optional custom role title, for example Developer, QA or Designer." },
                            "dept": { "type": "string", "description": "Optional custom role department." },
                            "duties": { "type": "array", "items": { "type": "string" }, "description": "Optional short list of duties for the custom role." },
                            "tone": { "type": "string", "enum": ["brown", "orange", "red", "green", "blue", "purple", "pink"], "description": "Optional colour from the Roster palette." },
                            "tools": { "type": "array", "items": { "type": "string", "enum": ["add_job", "move_job", "assign_job", "request_approval", "propose_rule", "report_incident", "list_board", "open_candidate", "ask_candidate", "propose_hire", "endorse_hire"] }, "description": "Optional tool set for the custom role." }
                        },
                        "required": ["candidate", "name", "why"]
                    }
                }
            }),
            "endorse_hire" => json!({
                "type": "function",
                "function": {
                    "name": "endorse_hire",
                    "description": "Chief of Staff only. After the team talks about a hire proposal in # general, endorse it (one hire card goes to Teck and says the Chief of Staff agreed) or turn it down (no card goes to Teck).",
                    "parameters": {
                        "type": "object",
                        "properties": {
                            "candidate": { "type": "integer", "description": "The candidate id from the proposal." },
                            "decision": { "type": "string", "enum": ["endorse", "decline"], "description": "Endorse the hire for a card, or turn it down." },
                            "name": { "type": "string", "description": "The bot's name to put on the card (for endorse)." },
                            "why": { "type": "string", "description": "One line on why (for endorse or decline)." }
                        },
                        "required": ["candidate", "decision", "why"]
                    }
                }
            }),
            _ => continue,
        };
        specs.push(spec);
    }
    specs
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty())
}

fn arg_str_array(args: &Value, key: &str) -> Vec<String> {
    args.get(key)
        .and_then(|v| v.as_array())
        .map(|list| {
            list.iter()
                .filter_map(|item| item.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

/// Read a custom role from tool arguments when any role field is present.
fn role_from_args(args: &Value) -> Option<CustomRoleInput> {
    let mut title = arg_str(args, "title").unwrap_or("").to_string();
    let dept = arg_str(args, "dept").unwrap_or("").to_string();
    let duties = arg_str_array(args, "duties");
    let tone = arg_str(args, "tone").unwrap_or("").to_string();
    let tools = arg_str_array(args, "tools");
    let other_fields = !dept.is_empty() || !duties.is_empty() || !tone.is_empty() || !tools.is_empty();
    if title.is_empty() {
        if let Some(position) = arg_str(args, "position") {
            if crate::positions::find_position(position).is_none() {
                if other_fields {
                    title = crate::hire::title_case(position);
                } else {
                    // Let open_candidate's position path title-case the custom role.
                    return None;
                }
            }
        }
    }
    if title.is_empty() && !other_fields {
        return None;
    }
    Some(CustomRoleInput { title, dept, duties, tone, tools })
}

fn normalize_hand_token(raw: &str) -> String {
    raw.trim()
        .trim_start_matches('@')
        .trim_matches(|c: char| !c.is_alphanumeric() && c != '-' && c != '_')
        .to_lowercase()
}

/// Resolve a hand by id, name, first name, role or title.
fn resolve_hand(conn: &Connection, reference: &str) -> Result<Hand, String> {
    let cleaned = reference.trim().trim_start_matches('#');
    let hands = list_hands(conn)?;
    if hands.is_empty() {
        return Err("There are no hands on the team yet.".to_string());
    }
    if let Ok(id) = cleaned.parse::<i64>() {
        if let Some(hand) = hands.iter().find(|h| h.id == id) {
            return Ok(hand.clone());
        }
    }
    let token = normalize_hand_token(cleaned);
    let matches = |hand: &Hand| {
        let full = hand.name.to_lowercase().replace(' ', "");
        let first = hand.name.split_whitespace().next().unwrap_or("").to_lowercase();
        let title_dash = hand.title.to_lowercase().replace(' ', "-");
        let title_plain = hand.title.to_lowercase().replace(' ', "");
        let dept = hand.dept.to_lowercase().replace(' ', "");
        [
            normalize_hand_token(&hand.name),
            full,
            first,
            normalize_hand_token(&hand.title),
            title_dash,
            title_plain,
            hand.position.to_lowercase(),
            hand.position.trim_start_matches("custom-").to_string(),
            dept,
        ]
        .iter()
        .any(|candidate| candidate == &token)
    };
    if let Some(hand) = hands.iter().find(|h| matches(h)) {
        return Ok(hand.clone());
    }
    let known: Vec<String> = hands.iter().map(|h| format!("{} ({})", h.name, h.title)).collect();
    Err(format!(
        "No hand matches \"{reference}\". Hands on the team: {}",
        known.join("; ")
    ))
}

/// Resolve a job reference (id or title, exact or partial) to a job id.
fn resolve_job(conn: &Connection, reference: &str) -> Result<i64, String> {
    let cleaned = reference.trim().trim_start_matches('#');
    if let Ok(id) = cleaned.parse::<i64>() {
        if get_job(conn, id)?.is_some() {
            return Ok(id);
        }
    }
    let jobs = list_jobs(conn)?;
    let lower = cleaned.to_lowercase();
    if let Some(job) = jobs.iter().find(|j| j.title.to_lowercase() == lower) {
        return Ok(job.id);
    }
    if let Some(job) = jobs.iter().find(|j| j.title.to_lowercase().contains(&lower)) {
        return Ok(job.id);
    }
    let known: Vec<String> = jobs.iter().map(|j| format!("#{} {}", j.id, j.title)).collect();
    if known.is_empty() {
        Err("There are no jobs on the board yet.".to_string())
    } else {
        Err(format!("No job matches \"{reference}\". Jobs on the board: {}", known.join("; ")))
    }
}

/// Execute a tool call for a hand. Every write goes through the same store
/// functions as the UI, so the approval gate and the board rules always hold.
/// A call to a tool that is not on the hand's record is refused and logged as
/// an incident.
pub fn dispatch_tool(conn: &Connection, hand: &Hand, name: &str, args: &Value) -> Result<String, String> {
    if !hand_allows_tool(hand, name) {
        let detail = format!(
            "{} ({}) tried to use the {} tool, which is not on its record.",
            hand.name, hand.title, name
        );
        let _ = add_incident_conn(
            conn,
            None,
            "Stay inside your tools. If a tool is not on your record, do not use it.",
            &hand.name,
            &detail,
        );
        return Err(format!(
            "Refused: the {name} tool is not on your record. This was logged in the incident log."
        ));
    }
    match name {
        "add_job" => {
            let title = arg_str(args, "title").ok_or_else(|| "add_job needs a title.".to_string())?;
            let detail = arg_str(args, "detail").unwrap_or("");
            let owner = match arg_str(args, "owner") {
                Some(reference) => resolve_hand(conn, reference)?,
                None => hand.clone(),
            };
            let job = add_job_conn(conn, title, detail, owner.id)?;
            Ok(format!("Added job #{} \"{}\" to the board with {} as owner.", job.id, job.title, owner.name))
        }
        "assign_job" => {
            let reference = match args.get("job") {
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
                _ => return Err("assign_job needs a job id or title.".to_string()),
            };
            let owner_ref = arg_str(args, "owner").ok_or_else(|| "assign_job needs an owner hand name or role.".to_string())?;
            if normalize_hand_token(owner_ref) == "teck" {
                return Err("Teck's own jobs stay with Teck. Pick a hand for this job.".to_string());
            }
            let job_id = resolve_job(conn, &reference)?;
            let owner = resolve_hand(conn, owner_ref)?;
            let job = assign_job_conn(conn, job_id, owner.id)?;
            Ok(format!("Assigned job #{} \"{}\" to {} ({}).", job.id, job.title, owner.name, owner.title))
        }
        "move_job" => {
            let reference = match args.get("job") {
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
                _ => return Err("move_job needs a job id or title.".to_string()),
            };
            let status = arg_str(args, "status")
                .map(|s| s.to_lowercase())
                .ok_or_else(|| "move_job needs a status: backlog, open, doing or done.".to_string())?;
            let job_id = resolve_job(conn, &reference)?;
            let detail = args.get("detail").and_then(|v| v.as_str());
            let job = move_job_with_detail_conn(conn, job_id, &status, detail)?;
            let wrote = if detail.map(|d| !d.trim().is_empty()).unwrap_or(false) { " The deliverable is saved in the job detail." } else { "" };
            Ok(format!("Moved job #{} \"{}\" to {}.{}", job.id, job.title, job.status, wrote))
        }
        "request_approval" => {
            let kind = arg_str(args, "kind").ok_or_else(|| "request_approval needs a kind.".to_string())?;
            let title = arg_str(args, "title").ok_or_else(|| "request_approval needs a title.".to_string())?;
            let content = arg_str(args, "content")
                .ok_or_else(|| "request_approval needs the exact content.".to_string())?;
            let recipient = arg_str(args, "recipient");
            let approval = request_approval_conn(
                conn,
                Some(hand.id),
                &hand.name,
                kind,
                title,
                recipient,
                content,
            )?;
            Ok(format!(
                "Approval #{} is waiting on Teck's card. Nothing has been sent. The exact content is: {}",
                approval.id, approval.content
            ))
        }
        "propose_rule" => {
            let text = arg_str(args, "text").ok_or_else(|| "propose_rule needs the rule text.".to_string())?;
            let rule = add_rule_conn(conn, text, &hand.name)?;
            Ok(format!("Rule #{} was added to the handbook: {}", rule.id, rule.text))
        }
        "report_incident" => {
            let detail = arg_str(args, "detail").ok_or_else(|| "report_incident needs a detail.".to_string())?;
            let rule_id = args.get("rule_id").and_then(|v| v.as_i64());
            let mut rule_text = arg_str(args, "rule_text").unwrap_or("").to_string();
            if let Some(id) = rule_id {
                if let Some(rule) = list_rules(conn)?.into_iter().find(|r| r.id == id) {
                    if rule_text.is_empty() {
                        rule_text = rule.text;
                    }
                }
            }
            if rule_text.is_empty() {
                rule_text = "Company rule".to_string();
            }
            let incident = add_incident_conn(conn, rule_id, &rule_text, &hand.name, detail)?;
            Ok(format!("Incident #{} was logged in the incident log.", incident.id))
        }
        "list_board" => {
            let jobs = list_jobs(conn)?;
            if jobs.is_empty() {
                return Ok("The board is empty.".to_string());
            }
            let lines: Vec<String> = jobs
                .iter()
                .map(|j| {
                    let detail = if j.detail.trim().is_empty() {
                        String::new()
                    } else {
                        format!(" — {}", j.detail.trim().chars().take(200).collect::<String>())
                    };
                    format!("#{} [{}] {} (owner: {}){}", j.id, j.status, j.title, j.owner_name, detail)
                })
                .collect();
            Ok(lines.join("\n"))
        }
        "open_candidate" => {
            let position = arg_str(args, "position").unwrap_or("");
            let reason = arg_str(args, "reason").unwrap_or("");
            let role = role_from_args(args);
            let candidate = crate::hire::open_candidate_with_role_conn(conn, position, reason, role.as_ref())?;
            Ok(format!(
                "Candidate #{} opened for {} ({}). It is not hired yet and has no channel. Profile: {} Ask it two real questions with ask_candidate, then bring Teck the pick with propose_hire.",
                candidate.id, candidate.title, candidate.position, candidate.profile
            ))
        }
        "ask_candidate" => Err("ask_candidate runs through the chat loop. Send the candidate id and question.".to_string()),
        "propose_hire" => {
            let candidate_id = args
                .get("candidate")
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('#').parse().ok())))
                .ok_or_else(|| "propose_hire needs the candidate id.".to_string())?;
            let name = arg_str(args, "name").ok_or_else(|| "propose_hire needs a name for the bot.".to_string())?;
            let why = arg_str(args, "why").ok_or_else(|| "propose_hire needs a one-line reason.".to_string())?;
            if let Some(role) = role_from_args(args) {
                let hint = arg_str(args, "position").unwrap_or("");
                crate::hire::update_candidate_role_conn(conn, candidate_id, hint, &role)?;
            }
            match crate::hire::request_hire_conn(conn, hand, candidate_id, name, why)? {
                crate::hire::HireRequestOutcome::Card(approval) => Ok(format!(
                    "Approval #{} is waiting on Teck's card to hire {} as {}. The card says the Chief of Staff agreed. Nothing happens until Teck approves; Edit can change the name or role and Discard adds nobody.",
                    approval.id,
                    name,
                    approval.title.trim_start_matches(&format!("Hire {name} as "))
                )),
                crate::hire::HireRequestOutcome::AwaitingChief { candidate_id, title } => Ok(format!(
                    "Proposal for candidate #{candidate_id} ({title}) recorded for the Chief of Staff. Talk about it in # general with your teammates and mention @Chief of Staff so they answer; the Chief of Staff must endorse it with endorse_hire before a card goes to Teck. No card exists yet."
                )),
            }
        }
        "endorse_hire" => {
            let candidate_id = args
                .get("candidate")
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('#').parse().ok())))
                .ok_or_else(|| "endorse_hire needs the candidate id.".to_string())?;
            let decision = arg_str(args, "decision").ok_or_else(|| "endorse_hire needs a decision: endorse or decline.".to_string())?;
            let name = arg_str(args, "name");
            let why = arg_str(args, "why");
            crate::hire::endorse_hire_conn(conn, hand, candidate_id, decision, name, why)
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}

/// A short line the UI shows when a hand uses a tool.
pub fn summarize_tool(name: &str, args: &Value, result: &str) -> String {
    match name {
        "add_job" => format!("Added job: {}", arg_str(args, "title").unwrap_or("untitled")),
        "assign_job" => format!(
            "Assigned job {} to {}",
            arg_str(args, "job").unwrap_or("job"),
            arg_str(args, "owner").unwrap_or("a hand")
        ),
        "move_job" => format!(
            "Moved \"{}\" to {}",
            arg_str(args, "job").unwrap_or("job"),
            arg_str(args, "status").unwrap_or("?").to_lowercase()
        ),
        "open_candidate" => format!(
            "Opened a {} candidate",
            arg_str(args, "title").or_else(|| arg_str(args, "position")).unwrap_or("?")
        ),
        "ask_candidate" => "Interviewed a candidate".to_string(),
        "propose_hire" => format!("Proposed a hire: {}", arg_str(args, "name").unwrap_or("candidate")),
        "endorse_hire" => {
            if arg_str(args, "decision").map(|d| d.to_lowercase().starts_with("decline")).unwrap_or(false) {
                "Turned down a hire proposal".to_string()
            } else {
                "Endorsed a hire".to_string()
            }
        }
        "request_approval" => format!("Asked for sign-off: {}", arg_str(args, "title").unwrap_or("approval")),
        "propose_rule" => "Proposed a handbook rule".to_string(),
        "report_incident" => "Reported an incident".to_string(),
        "list_board" => "Read the job board".to_string(),
        _ => result.chars().take(80).collect(),
    }
}

fn first_number_after(text: &str, marker: &str) -> Option<i64> {
    let rest = text.split_once(marker)?.1.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// A short lowercase chip for the chat UI plus what it opens when clicked.
pub fn tool_chip(name: &str, args: &Value, result: &str, ok: bool) -> ToolAction {
    if !ok {
        return ToolAction {
            kind: "note".to_string(),
            id: None,
            label: format!("{} failed", name.replace('_', " ")),
        };
    }
    match name {
        "add_job" => {
            let id = first_number_after(result, "Added job #");
            ToolAction {
                kind: if id.is_some() { "job".to_string() } else { "note".to_string() },
                id,
                label: id.map(|i| format!("added job #{i}")).unwrap_or_else(|| "added a job".to_string()),
            }
        }
        "move_job" => {
            let id = first_number_after(result, "Moved job #");
            let status = if result.contains(" to done") {
                "done"
            } else if result.contains(" to doing") {
                "doing"
            } else if result.contains(" to review") {
                "review"
            } else if result.contains(" to open") {
                "open"
            } else if result.contains(" to backlog") {
                "backlog"
            } else {
                "next"
            };
            ToolAction {
                kind: if id.is_some() { "job".to_string() } else { "note".to_string() },
                id,
                label: match id {
                    Some(i) => format!("moved job #{i} to {status}"),
                    None => format!("moved a job to {status}"),
                },
            }
        }
        "assign_job" => {
            let id = first_number_after(result, "Assigned job #");
            let owner = result.split_once(" to ").map(|(_, rest)| rest.split(" (").next().unwrap_or(rest).trim().to_string()).unwrap_or_default();
            ToolAction {
                kind: if id.is_some() { "job".to_string() } else { "note".to_string() },
                id,
                label: match id {
                    Some(i) if !owner.is_empty() => format!("assigned job #{i} to {owner}"),
                    Some(i) => format!("assigned job #{i}"),
                    None => "assigned a job".to_string(),
                },
            }
        }
        "request_approval" => {
            let id = first_number_after(result, "Approval #");
            ToolAction {
                kind: if id.is_some() { "approval".to_string() } else { "note".to_string() },
                id,
                label: id.map(|i| format!("sent approval #{i}")).unwrap_or_else(|| "sent an approval".to_string()),
            }
        }
        "propose_hire" => {
            let id = first_number_after(result, "Approval #");
            if let Some(i) = id {
                ToolAction { kind: "approval".to_string(), id: Some(i), label: format!("sent hire card #{i}") }
            } else {
                let candidate = first_number_after(result, "candidate #");
                ToolAction {
                    kind: "note".to_string(),
                    id: None,
                    label: candidate
                        .map(|c| format!("proposed candidate #{c} to the Chief of Staff"))
                        .unwrap_or_else(|| "proposed a hire".to_string()),
                }
            }
        }
        "endorse_hire" => {
            let id = first_number_after(result, "Approval #");
            if let Some(i) = id {
                ToolAction { kind: "approval".to_string(), id: Some(i), label: format!("sent hire card #{i}") }
            } else if result.contains("Turned down") {
                let candidate = first_number_after(result, "candidate #");
                ToolAction {
                    kind: "note".to_string(),
                    id: None,
                    label: candidate
                        .map(|c| format!("turned down candidate #{c}"))
                        .unwrap_or_else(|| "turned down a hire".to_string()),
                }
            } else {
                ToolAction { kind: "note".to_string(), id: None, label: "endorsed a hire".to_string() }
            }
        }
        "open_candidate" => {
            let id = first_number_after(result, "Candidate #");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("opened candidate #{i}")).unwrap_or_else(|| "opened a candidate".to_string()),
            }
        }
        "ask_candidate" => {
            let id = args
                .get("candidate")
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('#').parse().ok())));
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("interviewed candidate #{i}")).unwrap_or_else(|| "interviewed a candidate".to_string()),
            }
        }
        "propose_rule" => {
            let id = first_number_after(result, "Rule #");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("added rule #{i}")).unwrap_or_else(|| "added a rule".to_string()),
            }
        }
        "report_incident" => {
            let id = first_number_after(result, "Incident #");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("reported incident #{i}")).unwrap_or_else(|| "reported an incident".to_string()),
            }
        }
        "list_board" => ToolAction { kind: "note".to_string(), id: None, label: "read the board".to_string() },
        _ => ToolAction { kind: "note".to_string(), id: None, label: "used a tool".to_string() },
    }
}
