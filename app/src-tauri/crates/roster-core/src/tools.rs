use rusqlite::Connection;
use serde_json::{json, Value};

use crate::db::{
    add_comment_conn, add_incident_conn, add_job_as_conn, add_rule_as_conn, amend_incident_conn,
    archive_job_as_conn, assign_job_as_conn, check_card_facts, clear_done_as_conn, get_approval, get_channel, get_job,
    hand_allows_tool, insert_message, list_approvals, list_audit, list_hands, list_incidents, list_jobs, list_messages,
    list_rules, load_settings, move_job_with_detail_as_conn, request_approval_full_conn, request_channel_conn,
    retract_approval_conn, search_jobs_conn, set_approval_channel_conn, set_waiting_as_conn, start_direct_chat_conn,
    update_job_as_conn, CardContext,
};
use crate::models::{CardFact, CustomRoleInput, Hand, JobPatch, ToolAction, APPROVAL_KINDS};

/// One plain line for each live tool, used by the prompt and the tool specs.
pub const TOOL_LINES: [(&str, &str); 56] = [
    ("add_job", "add a new job; you own it unless another hand is named"),
    ("hand_off_job", "pass a job to another hand with a note and the files you made"),
    ("job_thread", "read any job's comments and history"),
    ("move_job", "move a job (open -> doing -> done) and save the deliverable in detail"),
    ("assign_job", "give a job to the role that owns it"),
    ("edit_job", "change a job's title, detail, status, owner or due date"),
    ("remove_job", "archive a job with a reason"),
    ("clear_done", "remove finished jobs"),
    ("request_approval", "raise a real approval card with exact words and facts; nothing is sent"),
    ("draft_approval", "write exact card text as a dry run; then call request_approval"),
    ("my_cards", "read your own approval cards"),
    ("propose_rule", "add a short rule to the handbook"),
    ("report_incident", "log a real broken rule with consequences in one line"),
    ("list_board", "read open jobs with id, status, owner and detail"),
    ("search_board", "find jobs by owner, status or text"),
    ("list_hands", "see the team, roles and workload"),
    ("get_settings", "see the spend cap and spend so far"),
    ("list_incidents", "read recent incidents"),
    ("list_approvals", "read approval cards and their status"),
    ("waiting_on_owner", "read what is waiting on the owner; only when you need it"),
    ("retract_approval", "pull back or amend your own pending approval card"),
    ("amend_incident", "correct a wrong incident entry; the original is kept"),
    ("read_rules", "read the handbook and rule status"),
    ("list_channel", "read recent chat messages in a channel"),
    ("add_comment", "add a comment to a job"),
    ("open_candidate", "open a bot candidate for a built-in or custom role"),
    ("ask_candidate", "ask a candidate one short question"),
    ("propose_hire", "propose an interviewed candidate for a hire card"),
    ("endorse_hire", "Chief of Staff only: endorse or decline a hire proposal"),
    ("set_waiting", "move a job to waiting and say who it waits on"),
    ("create_channel", "ask the owner to create a channel; nothing exists until approved"),
    ("start_direct_chat", "open a direct chat record with another hand; the owner can read it"),
    ("sales_records", "Sales only: read contacts and deals"),
    ("save_contact", "Sales only: add or update a contact"),
    ("save_deal", "Sales only: add or update a deal"),
    ("support_records", "Support only: read tickets, notes and refunds"),
    ("save_ticket", "Support only: open or update a ticket"),
    ("add_ticket_note", "Support only: add a note to a ticket"),
    ("escalate_ticket", "Support only: escalate a ticket with an approval card"),
    ("log_refund", "Support only: log a refund under $250"),
    ("finance_records", "Finance only: read spend, invoices and month total"),
    ("save_spend", "Finance only: add or update a spend entry"),
    ("save_invoice", "Finance only: add or update an invoice"),
    ("ops_records", "Ops only: read suppliers, orders, schedules and blocker"),
    ("save_supplier", "Ops only: add or update a supplier"),
    ("save_order", "Ops only: add or update an order"),
    ("save_schedule", "Ops only: add or update a schedule"),
    ("set_blocker", "Ops only: set or clear the one-line blocker flag"),
    ("my_machine", "see your own machine folder, power, file count, size and last activity"),
    ("list_my_files", "list the files on your own machine with size and time"),
    ("read_my_file", "read a text file inside your own machine folder"),
    ("write_my_file", "write a file inside your own machine folder; creates folders as needed"),
    ("edit_my_file", "replace exact text in a file inside your own machine folder"),
    ("run_command", "run a simple shell command inside your own machine folder, 60 second limit"),
    ("open_page", "open a web page on the allowed list, or a local page inside your own folder"),
    ("read_page", "read the open page text and save a screenshot in your own machine folder"),
];

pub fn tool_line(name: &str) -> Option<&'static str> {
    TOOL_LINES.iter().find(|(n, _)| *n == name).map(|(_, line)| *line)
}

pub fn tool_names() -> Vec<&'static str> {
    TOOL_LINES.iter().map(|(n, _)| *n).collect()
}

fn tool_spec(name: &str, description: &str, properties: Value, required: &[&str]) -> Value {
    json!({
        "type": "function",
        "function": {
            "name": name,
            "description": description,
            "parameters": {
                "type": "object",
                "properties": properties,
                "required": required
            }
        }
    })
}

/// JSON schemas for the live tools a role has today.
pub fn tool_specs(allowed: &[String]) -> Vec<Value> {
    let all_tools = crate::positions::ALL_TOOLS;
    let mut specs = Vec::new();
    for name in all_tools {
        if !allowed.iter().any(|a| a == name) {
            continue;
        }
        let spec = match name {
            "add_job" => tool_spec(
                name,
                "Add a job to the shared board. Read the board first and never add a job that already exists. You own it unless you name another hand with owner.",
                json!({
                    "title": { "type": "string", "description": "Short job title, 140 characters or fewer." },
                    "detail": { "type": "string", "description": "Optional detail about what done looks like." },
                    "owner": { "type": "string", "description": "Optional hand name or role to own the job. Leave empty to own it yourself." }
                }),
                &["title"],
            ),
            "hand_off_job" => tool_spec(
                name,
                "Pass a job to another hand. The handoff carries the job, a short note and the files or paths you made. Real files are copied into the other hand's machine folder, that hand becomes the one owner, wakes and picks up the job, and the job shows it is waiting on that hand. Pass files by their path inside your own machine folder, for example notes.txt or index.html.",
                json!({
                    "job": { "type": "string", "description": "The job id (for example 12) or the job title." },
                    "to": { "type": "string", "description": "The hand to pass the job to: name, role or id." },
                    "note": { "type": "string", "description": "A short note for the receiving hand: what is done and what to do next." },
                    "files": { "type": "array", "items": { "type": "string" }, "description": "Paths of the files you made, inside your own machine folder." }
                }),
                &["job", "to"],
            ),
            "job_thread" => tool_spec(
                name,
                "Read the comments and full history of any job on the board, whoever owns it.",
                json!({
                    "job": { "type": "string", "description": "The job id (for example 12) or the job title." }
                }),
                &["job"],
            ),
            "assign_job" => tool_spec(
                name,
                "Assign a job to the hand whose role owns that work. Decide by role; only jobs the owner says are their own stay with them.",
                json!({
                    "job": { "type": "string", "description": "The job id (for example 12) or the job title." },
                    "owner": { "type": "string", "description": "The hand's name, role or title." }
                }),
                &["job", "owner"],
            ),
            "move_job" => tool_spec(
                name,
                "Move a job (backlog -> open -> doing -> done) and write the real deliverable into the job's detail. No approval is needed for board work. Moving a job clears any waiting state.",
                json!({
                    "job": { "type": "string", "description": "The job id (for example 12) or the job title." },
                    "status": { "type": "string", "enum": ["backlog", "open", "doing", "done"], "description": "The column to move the job to." },
                    "detail": { "type": "string", "description": "Optional: the real deliverable (the text, plan, draft or checklist)." }
                }),
                &["job", "status"],
            ),
            "set_waiting" => tool_spec(
                name,
                "Move a job to the real waiting state and say who it waits on: a hand, a client or anything else. The board shows Waiting on <name>. It clears when the job moves again.",
                json!({
                    "job": { "type": "string", "description": "The job id or title." },
                    "waiting_on": { "type": "string", "description": "Who or what the job waits on, for example a hand name or a client." }
                }),
                &["job", "waiting_on"],
            ),
            "create_channel" => tool_spec(
                name,
                "Ask the owner to create a new channel. Nothing is created until the owner approves the card; only the owner can create channels. Give a short lowercase name and one line on what the channel is for.",
                json!({
                    "name": { "type": "string", "description": "Channel name, 40 characters or fewer." },
                    "purpose": { "type": "string", "description": "One short line on what the channel is for." }
                }),
                &["name"],
            ),
            "start_direct_chat" => tool_spec(
                name,
                "Open a direct chat record with another hand when a handoff needs a private word. The owner can read every direct chat between hands, so never put secrets, passwords or credentials in it.",
                json!({
                    "hand": { "type": "string", "description": "The other hand's name, role or id." },
                    "message": { "type": "string", "description": "Optional first message for the other hand. The owner can read it." }
                }),
                &["hand"],
            ),
            "edit_job" => tool_spec(
                name,
                "Change a job's title, detail, status, owner or due date. Only send the fields you want to change.",
                json!({
                    "job": { "type": "string", "description": "The job id or title." },
                    "title": { "type": "string", "description": "New title." },
                    "detail": { "type": "string", "description": "New detail." },
                    "status": { "type": "string", "enum": ["backlog", "open", "doing", "done"] },
                    "owner": { "type": "string", "description": "New owner name, role or title." },
                    "due_date": { "type": "string", "description": "Due date as YYYY-MM-DD, or empty to clear it." }
                }),
                &["job"],
            ),
            "remove_job" => tool_spec(
                name,
                "Archive a job out of the way. Give a short plain reason.",
                json!({
                    "job": { "type": "string", "description": "The job id or title." },
                    "reason": { "type": "string", "description": "Why this job is being archived." }
                }),
                &["job", "reason"],
            ),
            "clear_done" => tool_spec(
                name,
                "Remove every finished job from the board.",
                json!({}),
                &[],
            ),
            "request_approval" => tool_spec(
                name,
                "Raise a real approval card for anything that would leave the app: a message, a hire, a rule, a channel, a spend or other. The card shows the owner your exact words; the owner can edit them. List every fact the card uses (names, numbers, prices, client details). If you do not have a fact, mark it MISSING and the tool refuses the card: ask the owner first. Nothing is sent by Roster; there is no email. Only a real card the owner approved counts as a decision.",
                json!({
                    "kind": { "type": "string", "enum": ["message", "hire", "rule", "channel", "spend", "other", "email", "payment", "post"] },
                    "title": { "type": "string", "description": "Short title shown on the approval card." },
                    "recipient": { "type": "string", "description": "Who or what the content is for, if any." },
                    "content": { "type": "string", "description": "The full exact text that would be sent or done once approved." },
                    "facts": { "type": "array", "items": { "type": "object", "properties": { "label": { "type": "string" }, "value": { "type": "string" } }, "required": ["label", "value"] }, "description": "Every fact the card uses, for example {label: 'Client', value: 'Northwind'} or {label: 'Price', value: '$1,200'}. Mark a fact you do not have as MISSING." },
                    "job": { "type": "string", "description": "Optional job id or title the card belongs to." },
                    "channel": { "type": "string", "description": "Optional chat id the card belongs to, for example general or hand-2." }
                }),
                &["kind", "title", "content"],
            ),
            "draft_approval" => tool_spec(
                name,
                "Dry run only. Write the exact card text you would raise, with the same fields as request_approval, without raising anything. Nothing appears in the owner's approval list. Edit the text if you need to, then call request_approval to raise the real card.",
                json!({
                    "kind": { "type": "string", "enum": ["message", "hire", "rule", "channel", "spend", "other", "email", "payment", "post"] },
                    "title": { "type": "string", "description": "Short title shown on the approval card." },
                    "recipient": { "type": "string", "description": "Who or what the content is for, if any." },
                    "content": { "type": "string", "description": "The full exact text that would be sent or done once approved." },
                    "facts": { "type": "array", "items": { "type": "object", "properties": { "label": { "type": "string" }, "value": { "type": "string" } }, "required": ["label", "value"] }, "description": "Every fact the card uses. Mark a fact you do not have as MISSING." },
                    "job": { "type": "string", "description": "Optional job id or title the card belongs to." },
                    "channel": { "type": "string", "description": "Optional chat id the card belongs to." }
                }),
                &["kind", "title", "content"],
            ),
            "my_cards" => tool_spec(
                name,
                "Read your own approval cards: pending, approved, discarded and marked done. Shows the final text the owner agreed to, and the original when the owner edited it. Never raise a card again once it is decided.",
                json!({ "status": { "type": "string", "enum": ["pending", "approved", "discarded", "done", "all"] } }),
                &[],
            ),
            "propose_rule" => tool_spec(
                name,
                "Add a short rule to the company handbook. It is accepted into the handbook right away.",
                json!({
                    "text": { "type": "string", "description": "The rule, 280 characters or fewer." }
                }),
                &["text"],
            ),
            "report_incident" => tool_spec(
                name,
                "Log an incident only for a real broken rule with consequences. One short line is enough. Do not log wording slips and do not spiral into apologies.",
                json!({
                    "rule_id": { "type": "integer", "description": "The id of the handbook rule that was broken, when known." },
                    "rule_text": { "type": "string", "description": "The rule text or a short name of the rule." },
                    "detail": { "type": "string", "description": "What happened and what it broke, in one short line." }
                }),
                &["detail"],
            ),
            "list_board" => tool_spec(name, "Read every open job with id, status, owner and detail.", json!({}), &[]),
            "search_board" => tool_spec(
                name,
                "Find jobs by owner, status or text. Archived jobs stay out.",
                json!({
                    "owner": { "type": "string", "description": "Hand name, first name, role or title." },
                    "status": { "type": "string", "enum": ["backlog", "open", "doing", "done"] },
                    "text": { "type": "string", "description": "Words in the title or detail." }
                }),
                &[],
            ),
            "list_hands" => tool_spec(name, "See the team, their roles, what each owns and how loaded each hand is.", json!({}), &[]),
            "get_settings" => tool_spec(name, "See the spend cap and the spend so far.", json!({}), &[]),
            "list_incidents" => tool_spec(
                name,
                "Read recent incidents.",
                json!({ "limit": { "type": "integer", "description": "How many to show, up to 20." } }),
                &[],
            ),
            "list_approvals" => tool_spec(
                name,
                "Read approval cards with their status and history: pending, approved, edited or discarded.",
                json!({ "status": { "type": "string", "enum": ["pending", "approved", "discarded", "all"] } }),
                &[],
            ),
            "waiting_on_owner" => tool_spec(
                name,
                "Read the short list of what is waiting on the owner right now (pending approval cards). Call it only when the room asks what the owner needs to decide; only the Chief of Staff carries this list in the prompt.",
                json!({}),
                &[],
            ),
            "retract_approval" => tool_spec(
                name,
                "Pull back your own pending approval card (no extra fields), or amend its title, recipient or content. Decided cards are locked.",
                json!({
                    "approval": { "type": "integer", "description": "The approval id." },
                    "title": { "type": "string", "description": "New title to amend the pending card." },
                    "recipient": { "type": "string", "description": "New recipient to amend the pending card." },
                    "content": { "type": "string", "description": "New exact content to amend the pending card." }
                }),
                &["approval"],
            ),
            "amend_incident" => tool_spec(
                name,
                "Correct your own wrong incident entry. The original text is kept.",
                json!({
                    "incident": { "type": "integer", "description": "The incident id." },
                    "detail": { "type": "string", "description": "The corrected text." }
                }),
                &["incident", "detail"],
            ),
            "read_rules" => tool_spec(name, "Read the company handbook and whether proposed rules were accepted.", json!({}), &[]),
            "list_channel" => tool_spec(
                name,
                "Read recent chat history for a channel, for example general, hand-3 or dm-1-2.",
                json!({
                    "channel": { "type": "string", "description": "Channel id, for example general, hand-3 or dm-1-2." },
                    "limit": { "type": "integer", "description": "How many recent messages, up to 40." }
                }),
                &["channel"],
            ),
            "add_comment" => tool_spec(
                name,
                "Add a comment to a job's thread.",
                json!({
                    "job": { "type": "string", "description": "The job id or title." },
                    "content": { "type": "string", "description": "The comment, 1000 characters or fewer." }
                }),
                &["job", "content"],
            ),
            "open_candidate" => tool_spec(
                name,
                "Open a bot candidate for a role in Roster. The six built-in positions (chief-of-staff, sales, finance, support, ops, marketing) are quick picks, not a limit: custom roles are allowed. Set title, dept, duties, tone and tools for a custom role such as Developer, QA or Designer. The candidate is a bot in this app, not a person, and is not on the roster yet.",
                json!({
                    "position": { "type": "string", "description": "A built-in position id or a custom role title such as Developer, QA or Designer." },
                    "reason": { "type": "string", "description": "Why the team needs this role, in one line." },
                    "title": { "type": "string", "description": "Custom role title, for example Developer, QA or Designer." },
                    "dept": { "type": "string", "description": "Custom role department, for example Engineering." },
                    "duties": { "type": "array", "items": { "type": "string" }, "description": "A short list of 2 to 4 real duties." },
                    "tone": { "type": "string", "enum": ["brown", "orange", "red", "green", "blue", "purple", "pink"] },
                    "tools": { "type": "array", "items": { "type": "string" }, "description": "Ignored: every role gets the full current tool set from the build." }
                }),
                &["reason"],
            ),
            "ask_candidate" => tool_spec(
                name,
                "Ask a candidate bot one short interview question about the real work.",
                json!({
                    "candidate": { "type": "integer", "description": "The candidate id returned by open_candidate." },
                    "question": { "type": "string", "description": "A short, real question about the work." }
                }),
                &["candidate", "question"],
            ),
            "propose_hire" => tool_spec(
                name,
                "Propose an interviewed candidate for a hire under a name with a one-line reason. With a Chief of Staff, other hands' proposals wait for the Chief of Staff to endorse. With no Chief of Staff, any proposal goes straight to the owner as a card. Approving a card creates the hand; Discard adds nobody.",
                json!({
                    "candidate": { "type": "integer", "description": "The candidate id returned by open_candidate." },
                    "name": { "type": "string", "description": "The bot's name, 32 characters or fewer." },
                    "why": { "type": "string", "description": "One line on why this candidate fits." },
                    "position": { "type": "string", "description": "Optional custom role title or built-in position id." },
                    "title": { "type": "string", "description": "Optional custom role title." },
                    "dept": { "type": "string", "description": "Optional custom role department." },
                    "duties": { "type": "array", "items": { "type": "string" } },
                    "tone": { "type": "string", "enum": ["brown", "orange", "red", "green", "blue", "purple", "pink"] }
                }),
                &["candidate", "name", "why"],
            ),
            "endorse_hire" => tool_spec(
                name,
                "Chief of Staff only. After the team talks about a hire proposal, endorse it for a card to the owner or turn it down.",
                json!({
                    "candidate": { "type": "integer", "description": "The candidate id from the proposal." },
                    "decision": { "type": "string", "enum": ["endorse", "decline"] },
                    "name": { "type": "string", "description": "The bot's name to put on the card (for endorse)." },
                    "why": { "type": "string", "description": "One line on why (for endorse or decline)." }
                }),
                &["candidate", "decision", "why"],
            ),
            "my_machine" => tool_spec(
                name,
                "Show the real state of your own machine and workspace: its folder path on this computer (<company folder>/hands/<hand-slug>/), whether it is on or off, how many files it holds, total size in bytes and last activity.",
                json!({}),
                &[],
            ),
            "list_my_files" => tool_spec(
                name,
                "List the files inside your own machine folder with name, size and change time. Give path to list one subfolder (optional).",
                json!({
                    "path": { "type": "string", "description": "Optional subfolder inside your own machine folder, for example screenshots." }
                }),
                &[],
            ),
            "read_my_file" => tool_spec(
                name,
                "Read a text file inside your own machine folder. Paths outside your folder, parent paths (..) and links that point outside are refused. Files up to 256 KB can be read.",
                json!({
                    "path": { "type": "string", "description": "Path inside your own machine folder, for example index.html or src/styles.css." }
                }),
                &["path"],
            ),
            "write_my_file" => tool_spec(
                name,
                "Write a file inside your own workspace folder (<company folder>/hands/<hand-slug>/). Creates folders as needed. Paths outside your folder, parent paths (..), absolute paths and links that point outside are refused with the folder path. Each write is limited to 256 KB. The result gives the real full path; only say a file was saved when this succeeds.",
                json!({
                    "path": { "type": "string", "description": "Path inside your own machine folder, for example index.html or styles.css." },
                    "content": { "type": "string", "description": "The full text to write. Up to 256 KB." }
                }),
                &["path", "content"],
            ),
            "edit_my_file" => tool_spec(
                name,
                "Replace exact text once in a file inside your own machine folder. The old text must match exactly; the result must stay under 256 KB.",
                json!({
                    "path": { "type": "string", "description": "Path inside your own machine folder." },
                    "old": { "type": "string", "description": "Exact existing text to replace." },
                    "new": { "type": "string", "description": "New text to put in its place." }
                }),
                &["path", "old", "new"],
            ),
            "run_command" => tool_spec(
                name,
                "Run a simple shell command with the working directory pinned to your own machine folder. No elevation, no parent or absolute paths, no network downloads, no destructive or disk commands. Stops after 60 seconds and keeps at most 32 KB of output.",
                json!({
                    "command": { "type": "string", "description": "Simple command to run in your own machine folder, for example dir or ls, or python -m http.server." }
                }),
                &["command"],
            ),
            "open_page" => tool_spec(
                name,
                "Open a page in the browser. For a local page inside your own machine folder pass a relative path such as index.html. For a website pass a full http or https URL; the site must be on the owner's allowed list. If it is not allowed the owner sees an Allow button in chat and the page does not open yet.",
                json!({
                    "url": { "type": "string", "description": "A full http or https URL, or a relative file path inside your own machine folder such as index.html." }
                }),
                &["url"],
            ),
            "read_page" => tool_spec(
                name,
                "Read the visible text of the page you opened (trimmed to 4000 characters) and save a screenshot in your own workspace under screenshots/. The result gives the screenshot's real full path. If the browser cannot start, one plain line says so and you carry on with the rest of the job.",
                json!({}),
                &[],
            ),
            "sales_records" => tool_spec(name, "Sales only: read your contacts and deals.", json!({}), &[]),
            "save_contact" => tool_spec(
                name,
                "Sales only: add a contact or update one. Give id to update an existing contact, or leave it out to add a new one.",
                json!({
                    "id": { "type": "integer", "description": "Contact id to update. Leave out to add a new contact." },
                    "name": { "type": "string", "description": "Contact name." },
                    "company": { "type": "string", "description": "Company name." },
                    "email": { "type": "string", "description": "Email address." },
                    "phone": { "type": "string", "description": "Phone number." },
                    "last_contact": { "type": "string", "description": "Last contact date as YYYY-MM-DD, or empty." },
                    "next_follow_up": { "type": "string", "description": "Next follow-up date as YYYY-MM-DD, or empty." },
                    "notes": { "type": "string", "description": "Short notes." }
                }),
                &[],
            ),
            "save_deal" => tool_spec(
                name,
                "Sales only: add a deal or update one, including moving its stage. Stage is new, talking, quoted, won or lost. Give id to update an existing deal.",
                json!({
                    "id": { "type": "integer", "description": "Deal id to update. Leave out to add a new deal." },
                    "title": { "type": "string", "description": "Deal title." },
                    "contact": { "type": "integer", "description": "The contact id the deal belongs to." },
                    "stage": { "type": "string", "enum": ["new", "talking", "quoted", "won", "lost"] },
                    "value": { "type": "number", "description": "Deal value in dollars." },
                    "next_follow_up": { "type": "string", "description": "Next follow-up date as YYYY-MM-DD, or empty." },
                    "quote": { "type": "string", "description": "The exact quote text, when one was given." }
                }),
                &[],
            ),
            "support_records" => tool_spec(name, "Support only: read your tickets with notes and refunds.", json!({}), &[]),
            "save_ticket" => tool_spec(
                name,
                "Support only: open a ticket or update one. Status is open, waiting or solved. Give id to update an existing ticket.",
                json!({
                    "id": { "type": "integer", "description": "Ticket id to update. Leave out to open a new ticket." },
                    "subject": { "type": "string", "description": "Short ticket subject." },
                    "requester": { "type": "string", "description": "Who asked for help." },
                    "opened_date": { "type": "string", "description": "Opened date as YYYY-MM-DD. Defaults to today." },
                    "status": { "type": "string", "enum": ["open", "waiting", "solved"] }
                }),
                &[],
            ),
            "add_ticket_note" => tool_spec(
                name,
                "Support only: add a note to a ticket's thread.",
                json!({
                    "ticket": { "type": "integer", "description": "The ticket id." },
                    "content": { "type": "string", "description": "The note text." }
                }),
                &["ticket", "content"],
            ),
            "escalate_ticket" => tool_spec(
                name,
                "Support only: escalate a ticket to the owner. Raises a real approval card (kind other) with the exact reply text. Nothing is sent until the owner approves.",
                json!({
                    "ticket": { "type": "integer", "description": "The ticket id." },
                    "reply": { "type": "string", "description": "The exact reply text the owner should approve." },
                    "facts": { "type": "array", "items": { "type": "object", "properties": { "label": { "type": "string" }, "value": { "type": "string" } }, "required": ["label", "value"] }, "description": "Any extra facts the reply uses." }
                }),
                &["ticket", "reply"],
            ),
            "log_refund" => tool_spec(
                name,
                "Support only: log a refund under $250 on a ticket. A refund or credit of $250 or more stops: it raises an approval card for the owner and is not logged or promised until the owner approves.",
                json!({
                    "ticket": { "type": "integer", "description": "The ticket id." },
                    "amount": { "type": "number", "description": "Refund amount in dollars." },
                    "note": { "type": "string", "description": "The exact reply text for the customer." }
                }),
                &["ticket", "amount", "note"],
            ),
            "finance_records" => tool_spec(name, "Finance only: read spend entries, invoices and the current month's spend total.", json!({}), &[]),
            "save_spend" => tool_spec(
                name,
                "Finance only: add a spend entry or update one. Give id to update an existing entry.",
                json!({
                    "id": { "type": "integer", "description": "Spend id to update. Leave out to add a new entry." },
                    "vendor": { "type": "string", "description": "Who was paid." },
                    "amount": { "type": "number", "description": "Amount in dollars." },
                    "date": { "type": "string", "description": "Date as YYYY-MM-DD. Defaults to today." },
                    "category": { "type": "string", "description": "Category, for example Software or Office." },
                    "note": { "type": "string", "description": "Short note." }
                }),
                &[],
            ),
            "save_invoice" => tool_spec(
                name,
                "Finance only: add an invoice or update one, including its payment status. Status is unpaid, paid or overdue. Give id to update an existing invoice.",
                json!({
                    "id": { "type": "integer", "description": "Invoice id to update. Leave out to add a new invoice." },
                    "number": { "type": "string", "description": "Invoice number." },
                    "client": { "type": "string", "description": "Client name." },
                    "amount": { "type": "number", "description": "Amount in dollars." },
                    "status": { "type": "string", "enum": ["unpaid", "paid", "overdue"] },
                    "due_date": { "type": "string", "description": "Due date as YYYY-MM-DD, or empty." }
                }),
                &[],
            ),
            "ops_records" => tool_spec(name, "Ops only: read suppliers, orders, schedules and the blocker flag.", json!({}), &[]),
            "save_supplier" => tool_spec(
                name,
                "Ops only: add a supplier or update one. Give id to update an existing supplier.",
                json!({
                    "id": { "type": "integer", "description": "Supplier id to update. Leave out to add a new supplier." },
                    "name": { "type": "string", "description": "Supplier name." },
                    "contact": { "type": "string", "description": "Contact person, email or phone." },
                    "terms": { "type": "string", "description": "Payment or delivery terms." }
                }),
                &[],
            ),
            "save_order" => tool_spec(
                name,
                "Ops only: add an order or update one. Status is planned, ordered, shipped, received or cancelled.",
                json!({
                    "id": { "type": "integer", "description": "Order id to update. Leave out to add a new order." },
                    "supplier": { "type": "string", "description": "Supplier name." },
                    "item": { "type": "string", "description": "What was ordered." },
                    "expected_date": { "type": "string", "description": "Expected date as YYYY-MM-DD, or empty." },
                    "status": { "type": "string", "enum": ["planned", "ordered", "shipped", "received", "cancelled"] },
                    "note": { "type": "string", "description": "Short note." }
                }),
                &[],
            ),
            "save_schedule" => tool_spec(
                name,
                "Ops only: add a schedule entry or update one.",
                json!({
                    "id": { "type": "integer", "description": "Schedule id to update. Leave out to add a new entry." },
                    "title": { "type": "string", "description": "What is scheduled." },
                    "date": { "type": "string", "description": "Date as YYYY-MM-DD." },
                    "time": { "type": "string", "description": "Time of day, for example 09:30." },
                    "owner": { "type": "string", "description": "Who runs it." },
                    "note": { "type": "string", "description": "Short note." }
                }),
                &[],
            ),
            "set_blocker" => tool_spec(
                name,
                "Ops only: set the one-line blocker flag, or clear it with an empty line.",
                json!({
                    "line": { "type": "string", "description": "One line of what is blocking. Empty clears the flag." }
                }),
                &["line"],
            ),
            _ => continue,
        };
        specs.push(spec);
    }
    specs
}

fn arg_str<'a>(args: &'a Value, key: &str) -> Option<&'a str> {
    args.get(key).and_then(|v| v.as_str()).map(|s| s.trim()).filter(|s| !s.is_empty())
}

/// Fit hand text inside a hard limit at a clean word boundary. A hand must not
/// fail a tool just because it wrote a little too much.
fn fit_chars(text: &str, max: usize) -> String {
    let clean = text.trim();
    if clean.chars().count() <= max {
        return clean.to_string();
    }
    let mut out: String = clean.chars().take(max).collect();
    if let Some((idx, _)) = out.char_indices().rev().find(|(_, c)| c.is_whitespace()) {
        if idx > max / 2 {
            out.truncate(idx);
        }
    }
    out.trim_end().to_string()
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

fn arg_i64(args: &Value, key: &str) -> Option<i64> {
    args.get(key).and_then(|v| {
        v.as_i64()
            .or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('#').parse().ok()))
    })
}

fn arg_f64(args: &Value, key: &str) -> Option<f64> {
    args.get(key).and_then(|v| {
        v.as_f64()
            .or_else(|| v.as_str().and_then(|s| s.trim().trim_start_matches('$').replace(',', "").parse().ok()))
    })
}

/// Read the facts a card uses. Each fact is {label, value}; a plain string
/// "Label: value" is accepted too so a hand cannot lose its facts on a slip.
fn facts_from_args(args: &Value) -> Vec<CardFact> {
    let mut facts = Vec::new();
    let Some(list) = args.get("facts").and_then(|v| v.as_array()) else {
        return facts;
    };
    for item in list {
        match item {
            Value::Object(map) => {
                let label = map.get("label").and_then(|v| v.as_str()).unwrap_or("Fact").trim().to_string();
                let value = map
                    .get("value")
                    .map(|v| match v {
                        Value::String(s) => s.trim().to_string(),
                        Value::Null => String::new(),
                        other => other.to_string(),
                    })
                    .unwrap_or_default();
                facts.push(CardFact { label, value });
            }
            Value::String(s) => {
                let (label, value) = match s.split_once(':') {
                    Some((l, v)) => (l.trim().to_string(), v.trim().to_string()),
                    None => (s.trim().to_string(), "MISSING".to_string()),
                };
                facts.push(CardFact { label, value });
            }
            _ => {}
        }
    }
    facts
}

/// Resolve the optional job and chat a card belongs to.
fn card_place(conn: &Connection, args: &Value, current_channel: &str) -> Result<(Option<i64>, String, String), String> {
    let (job_id, job_title) = match job_ref(args) {
        Some(reference) => {
            let id = resolve_job(conn, &reference)?;
            let job = get_job(conn, id)?.ok_or_else(|| format!("Job {reference} does not exist."))?;
            (Some(id), job.title)
        }
        None => (None, String::new()),
    };
    let chat = arg_str(args, "channel").unwrap_or(current_channel).trim().to_string();
    Ok((job_id, job_title, chat))
}

/// The exact card text a dry run shows the hand. It is the same text the owner
/// sees once the real card is raised.
fn card_preview(hand: &Hand, kind: &str, title: &str, recipient: Option<&str>, content: &str, facts: &[CardFact], job_label: &str, chat: &str) -> String {
    let mut out = String::new();
    out.push_str("Approval card\n");
    out.push_str(&format!("Kind: {kind}\n"));
    out.push_str(&format!("Raised by: {}\n", hand.name));
    out.push_str(&format!("Title: {title}\n"));
    if let Some(r) = recipient {
        out.push_str(&format!("To: {r}\n"));
    }
    out.push_str(&format!("Job: {}\n", if job_label.is_empty() { "(none)" } else { job_label }));
    out.push_str(&format!("Chat: {}\n", if chat.is_empty() { "(none)" } else { chat }));
    if facts.is_empty() {
        out.push_str("Facts: (none)\n");
    } else {
        out.push_str("Facts:\n");
        for fact in facts {
            out.push_str(&format!("- {}: {}\n", fact.label, fact.value));
        }
    }
    out.push_str("Exact text:\n---\n");
    out.push_str(content);
    out.push_str("\n---");
    out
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
        if get_job(conn, id)?.map(|j| !j.archived).unwrap_or(false) {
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

fn job_ref(args: &Value) -> Option<String> {
    match args.get("job") {
        Some(Value::Number(n)) => Some(n.to_string()),
        Some(Value::String(s)) if !s.trim().is_empty() => Some(s.trim().to_string()),
        _ => None,
    }
}

/// Execute a tool call for a hand. Every write goes through the same store
/// functions as the UI, so the approval gate and the board rules always hold.
/// Permission comes from the live build tool list for the hand's role.
pub fn dispatch_tool(conn: &Connection, hand: &Hand, name: &str, args: &Value) -> Result<String, String> {
    dispatch_tool_at(conn, hand, name, args, "")
}

/// Same as dispatch_tool, with the chat the hand is talking in so a card it
/// raises knows which chat it belongs to.
pub fn dispatch_tool_at(conn: &Connection, hand: &Hand, name: &str, args: &Value, current_channel: &str) -> Result<String, String> {
    dispatch_tool_with_driver(conn, hand, name, args, current_channel, None)
}

/// Same as dispatch_tool_at, with an optional page driver for open_page and read_page.
pub fn dispatch_tool_with_driver(
    conn: &Connection,
    hand: &Hand,
    name: &str,
    args: &Value,
    current_channel: &str,
    driver: Option<&mut dyn crate::playbooks::BrowserDriver>,
) -> Result<String, String> {
    if let Some(role) = crate::positions::record_tool_role(name) {
        if hand.position != role {
            let role_title = crate::positions::find_position(role).map(|p| p.title).unwrap_or(role);
            return Err(format!(
                "Refused: the {name} tool reads and writes {role_title} records only. You are {} ({}), so you can read and write only your own role's records. Do not touch another role's records.",
                hand.title, hand.position
            ));
        }
    }
    if !hand_allows_tool(hand, name) {
        return Err(format!(
            "The {} tool is not part of this build for the {} role. Pick a tool from your live tool list.",
            name, hand.title
        ));
    }
    match name {
        "my_machine" => crate::machine_tools::my_machine(conn, hand),
        "list_my_files" => crate::machine_tools::list_my_files(conn, hand, args),
        "read_my_file" => crate::machine_tools::read_my_file(conn, hand, args),
        "write_my_file" => crate::machine_tools::write_my_file(conn, hand, args),
        "edit_my_file" => crate::machine_tools::edit_my_file(conn, hand, args),
        "run_command" => crate::machine_tools::run_command(conn, hand, args),
        "open_page" => crate::machine_tools::open_page(conn, hand, args, driver),
        "read_page" => crate::machine_tools::read_page(conn, hand, driver),
        "add_job" => {
            let title = fit_chars(arg_str(args, "title").ok_or_else(|| "add_job needs a title.".to_string())?, 140);
            let detail = fit_chars(arg_str(args, "detail").unwrap_or(""), 4000);
            let owner = match arg_str(args, "owner") {
                Some(reference) => resolve_hand(conn, reference)?,
                None => hand.clone(),
            };
            let job = add_job_as_conn(conn, &title, &detail, owner.id, &hand.name, Some(hand.id))?;
            Ok(format!("Added job #{} \"{}\" to the board with {} as owner.", job.id, job.title, owner.name))
        }
        "assign_job" => {
            let reference = job_ref(args).ok_or_else(|| "assign_job needs a job id or title.".to_string())?;
            let owner_ref = arg_str(args, "owner").ok_or_else(|| "assign_job needs an owner hand name or role.".to_string())?;
            let job_id = resolve_job(conn, &reference)?;
            let owner = resolve_hand(conn, owner_ref)?;
            let job = assign_job_as_conn(conn, job_id, owner.id, &hand.name, Some(hand.id))?;
            Ok(format!("Assigned job #{} \"{}\" to {} ({}).", job.id, job.title, owner.name, owner.title))
        }
        "hand_off_job" => {
            let reference = job_ref(args).ok_or_else(|| "hand_off_job needs a job id or title.".to_string())?;
            let to_ref = arg_str(args, "to")
                .or_else(|| arg_str(args, "hand"))
                .ok_or_else(|| "hand_off_job needs the hand to pass the job to.".to_string())?;
            let to = resolve_hand(conn, to_ref)?;
            let job_id = resolve_job(conn, &reference)?;
            let note = arg_str(args, "note").unwrap_or("");
            let files = arg_str_array(args, "files");
            let job = crate::db::handoff_job_as_conn(conn, job_id, hand, &to, note, &files)?;
            Ok(format!(
                "Handed off job #{} \"{}\" to {} (hand #{}). The note and file paths are on the job thread. The job is waiting on {} now; {} wakes next.",
                job.id, job.title, to.name, to.id, to.name, to.name
            ))
        }
        "job_thread" => {
            let reference = job_ref(args).ok_or_else(|| "job_thread needs a job id or title.".to_string())?;
            let job_id = resolve_job(conn, &reference)?;
            let job = get_job(conn, job_id)?.ok_or_else(|| format!("Job {job_id} does not exist."))?;
            let mut lines = vec![format!(
                "Job #{} \"{}\" [{}] owner {} — {}",
                job.id,
                job.title,
                job.status,
                job.owner_name,
                if job.detail.is_empty() { "no detail yet" } else { job.detail.as_str() }
            )];
            if job.status == "waiting" && !job.waiting_on.is_empty() {
                lines.push(format!("Waiting on {}.", job.waiting_on));
            }
            lines.push("Comments:".to_string());
            if job.comments.is_empty() {
                lines.push("- (no comments yet)".to_string());
            }
            for comment in &job.comments {
                lines.push(format!("- #{} {}: {}", comment.id, comment.author, comment.content));
            }
            let history: Vec<_> = list_audit(conn)?
                .into_iter()
                .filter(|e| e.ref_kind == "job" && e.ref_id == job_id.to_string())
                .collect();
            lines.push("History:".to_string());
            if history.is_empty() {
                lines.push("- (no history yet)".to_string());
            }
            for entry in history {
                lines.push(format!("- {} {}: {}", entry.actor, entry.action.replace('_', " "), entry.summary));
            }
            Ok(lines.join("\n"))
        }
        "move_job" => {
            let reference = job_ref(args).ok_or_else(|| "move_job needs a job id or title.".to_string())?;
            let status = arg_str(args, "status")
                .map(|s| s.to_lowercase())
                .ok_or_else(|| "move_job needs a status: backlog, open, doing or done.".to_string())?;
            let job_id = resolve_job(conn, &reference)?;
            let detail = args.get("detail").and_then(|v| v.as_str()).map(|d| fit_chars(d, 4000));
            let job = move_job_with_detail_as_conn(conn, job_id, &status, detail.as_deref(), &hand.name, Some(hand.id))?;
            let wrote = if detail.map(|d| !d.trim().is_empty()).unwrap_or(false) { " The deliverable is saved in the job detail." } else { "" };
            Ok(format!("Moved job #{} \"{}\" to {}.{}", job.id, job.title, job.status, wrote))
        }
        "edit_job" => {
            let reference = job_ref(args).ok_or_else(|| "edit_job needs a job id or title.".to_string())?;
            let job_id = resolve_job(conn, &reference)?;
            let owner_id = match arg_str(args, "owner") {
                Some(owner_ref) => Some(resolve_hand(conn, owner_ref)?.id),
                None => None,
            };
            let patch = JobPatch {
                title: args.get("title").and_then(|v| v.as_str()).map(|s| fit_chars(s, 140)),
                detail: args.get("detail").and_then(|v| v.as_str()).map(|s| fit_chars(s, 4000)),
                status: args.get("status").and_then(|v| v.as_str()).map(|s| s.to_string()),
                owner_id,
                due_date: args.get("due_date").and_then(|v| v.as_str()).map(|s| s.to_string()),
            };
            if patch.title.is_none()
                && patch.detail.is_none()
                && patch.status.is_none()
                && patch.owner_id.is_none()
                && patch.due_date.is_none()
            {
                return Err("edit_job needs at least one field to change: title, detail, status, owner or due_date.".to_string());
            }
            let job = update_job_as_conn(conn, job_id, &patch, &hand.name, Some(hand.id))?;
            let due = if job.due_date.is_empty() { "no due date".to_string() } else { format!("due {}", job.due_date) };
            Ok(format!(
                "Updated job #{} \"{}\" [{}] owner {} ({}).",
                job.id, job.title, job.status, job.owner_name, due
            ))
        }
        "set_waiting" => {
            let reference = job_ref(args).ok_or_else(|| "set_waiting needs a job id or title.".to_string())?;
            let raw = arg_str(args, "waiting_on").ok_or_else(|| "set_waiting needs who the job waits on.".to_string())?;
            let waiting_on = fit_chars(&resolve_hand(conn, raw).map(|h| h.name).unwrap_or_else(|_| raw.to_string()), 80);
            let job_id = resolve_job(conn, &reference)?;
            let job = set_waiting_as_conn(conn, job_id, &waiting_on, &hand.name, Some(hand.id))?;
            Ok(format!("Job #{} \"{}\" is now waiting on {}.", job.id, job.title, job.waiting_on))
        }
        "create_channel" => {
            let name = arg_str(args, "name").ok_or_else(|| "create_channel needs a name.".to_string())?;
            let purpose = arg_str(args, "purpose").unwrap_or("");
            let approval = request_channel_conn(conn, hand.id, &hand.name, name, purpose)?;
            set_approval_channel_conn(conn, approval.id, current_channel)?;
            Ok(format!(
                "Channel approval #{} is waiting on the owner's card. No channel exists until the owner approves it; the owner can Discard it or Edit it. Check list_approvals to see the decision.",
                approval.id
            ))
        }
        "start_direct_chat" => {
            let hand_ref = arg_str(args, "hand").ok_or_else(|| "start_direct_chat needs the other hand's name.".to_string())?;
            let other = resolve_hand(conn, hand_ref)?;
            let channel = start_direct_chat_conn(conn, hand, &other)?;
            let message = arg_str(args, "message").unwrap_or("");
            if !message.is_empty() {
                insert_message(conn, &channel.id, "hand", &hand.name, Some(hand.id), message)?;
            }
            let wrote = if message.is_empty() { "Say the first word with list_channel or by asking for the chat again with a message." } else { "The first message is saved in the chat record." };
            Ok(format!(
                "Direct chat #{} between {} and {} is open as a real chat record. The owner can read every direct chat, so never put secrets in it. {wrote}",
                channel.id, hand.name, other.name
            ))
        }
        "remove_job" => {
            let reference = job_ref(args).ok_or_else(|| "remove_job needs a job id or title.".to_string())?;
            let reason = fit_chars(arg_str(args, "reason").ok_or_else(|| "remove_job needs a short reason.".to_string())?, 280);
            let job_id = resolve_job(conn, &reference)?;
            let job = archive_job_as_conn(conn, job_id, &reason, &hand.name, Some(hand.id))?;
            Ok(format!("Archived job #{} \"{}\": {}", job.id, job.title, job.archive_reason))
        }
        "clear_done" => {
            let removed = clear_done_as_conn(conn, &hand.name, Some(hand.id))?;
            Ok(format!("Cleared {removed} finished {} from the board.", if removed == 1 { "job" } else { "jobs" }))
        }
        "request_approval" => {
            let kind = arg_str(args, "kind").ok_or_else(|| "request_approval needs a kind.".to_string())?.to_lowercase();
            if !APPROVAL_KINDS.contains(&kind.as_str()) {
                return Err(format!("Unknown approval kind \"{kind}\". Use one of: {}.", APPROVAL_KINDS.join(", ")));
            }
            let title = arg_str(args, "title").ok_or_else(|| "request_approval needs a title.".to_string())?;
            let content = arg_str(args, "content")
                .ok_or_else(|| "request_approval needs the exact content.".to_string())?;
            let recipient = arg_str(args, "recipient");
            let facts = facts_from_args(args);
            check_card_facts(&facts, title, content)?;
            // A hand never repeats a card that is already waiting or decided.
            for card in list_approvals(conn)? {
                if card.hand_id == Some(hand.id) && card.kind == kind && card.title.eq_ignore_ascii_case(title) {
                    if card.status == "pending" {
                        return Err(format!(
                            "Card #{} \"{}\" is already waiting on the owner. Do not raise it again. Use my_cards to read its status.",
                            card.id, card.title
                        ));
                    }
                    let by = card.decided_by.clone().unwrap_or_else(|| "the owner".to_string());
                    return Err(format!(
                        "Card #{} \"{}\" is already {} by {}. Do not raise it again. Use my_cards to read the final text the owner agreed to.",
                        card.id, card.title, card.status, by
                    ));
                }
            }
            let (job_id, job_title, chat) = card_place(conn, args, current_channel)?;
            let context = CardContext {
                facts: &facts,
                job_id,
                job_title: &job_title,
                chat_channel: &chat,
            };
            let approval = request_approval_full_conn(
                conn,
                Some(hand.id),
                &hand.name,
                &kind,
                title,
                recipient,
                content,
                &context,
            )?;
            Ok(format!(
                "Approval #{} is waiting on the owner's card. Nothing has been sent. The exact text the owner will see is:\n{}",
                approval.id, approval.content
            ))
        }
        "draft_approval" => {
            let kind = arg_str(args, "kind").ok_or_else(|| "draft_approval needs a kind.".to_string())?.to_lowercase();
            if !APPROVAL_KINDS.contains(&kind.as_str()) {
                return Err(format!("Unknown approval kind \"{kind}\". Use one of: {}.", APPROVAL_KINDS.join(", ")));
            }
            let title = arg_str(args, "title").ok_or_else(|| "draft_approval needs a title.".to_string())?;
            let content = arg_str(args, "content")
                .ok_or_else(|| "draft_approval needs the exact content.".to_string())?;
            let recipient = arg_str(args, "recipient");
            let facts = facts_from_args(args);
            check_card_facts(&facts, title, content)?;
            let (job_id, job_title, chat) = card_place(conn, args, current_channel)?;
            let job_label = match job_id {
                Some(id) => format!("#{id} {job_title}"),
                None => String::new(),
            };
            let preview = card_preview(hand, &kind, title, recipient, content, &facts, &job_label, &chat);
            Ok(format!(
                "Dry run only. Nothing is in the owner's approval list. Edit the text if you need to, then call request_approval with the same fields to raise the real card.\n\n{preview}"
            ))
        }
        "my_cards" => {
            let wanted = arg_str(args, "status").unwrap_or("all").to_lowercase();
            let cards: Vec<_> = list_approvals(conn)?
                .into_iter()
                .filter(|a| a.hand_id == Some(hand.id))
                .filter(|a| match wanted.as_str() {
                    "all" => true,
                    "done" => a.done_at.is_some(),
                    other => a.status == other,
                })
                .collect();
            if cards.is_empty() {
                return Ok("You have no approval cards that match.".to_string());
            }
            let mut lines = Vec::new();
            for a in cards {
                let mut head = format!("#{} [{}] {} ({}) — {}", a.id, a.status, a.title, a.kind, a.content);
                if !a.original_content.is_empty() {
                    head.push_str(&format!("\n  Edited by the owner. Original text before the edit: {}", a.original_content));
                }
                if let Some(by) = &a.decided_by {
                    let when = match &a.done_at {
                        Some(_) => " Marked done by the owner.",
                        None => "",
                    };
                    head.push_str(&format!("\n  Decided by {by}.{when}"));
                }
                lines.push(head);
            }
            Ok(lines.join("\n"))
        }
        "propose_rule" => {
            let text = fit_chars(arg_str(args, "text").ok_or_else(|| "propose_rule needs the rule text.".to_string())?, 280);
            let rule = add_rule_as_conn(conn, &text, &hand.name, Some(hand.id))?;
            Ok(format!("Rule #{} was accepted into the handbook: {}", rule.id, rule.text))
        }
        "report_incident" => {
            let detail = arg_str(args, "detail").ok_or_else(|| "report_incident needs a one-line detail.".to_string())?;
            if detail.chars().count() > 400 {
                return Err("Keep an incident to one short line (400 characters or fewer). Do not write an apology essay.".to_string());
            }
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
                    let due = if j.due_date.is_empty() { String::new() } else { format!(" due {}", j.due_date) };
                    let comments = if j.comments.is_empty() { String::new() } else { format!(" ({} comments)", j.comments.len()) };
                    let waiting = if j.status == "waiting" && !j.waiting_on.is_empty() { format!(" waiting on {}", j.waiting_on) } else { String::new() };
                    format!("#{} [{}]{} {} (owner: {}{}){}{}", j.id, j.status, waiting, j.title, j.owner_name, due, comments, detail)
                })
                .collect();
            Ok(lines.join("\n"))
        }
        "search_board" => {
            let jobs = search_jobs_conn(
                conn,
                arg_str(args, "owner"),
                arg_str(args, "status"),
                arg_str(args, "text"),
            )?;
            if jobs.is_empty() {
                return Ok("No jobs match that search.".to_string());
            }
            let lines: Vec<String> = jobs
                .iter()
                .map(|j| {
                    let due = if j.due_date.is_empty() { String::new() } else { format!(" due {}", j.due_date) };
                    let waiting = if j.status == "waiting" && !j.waiting_on.is_empty() { format!(" waiting on {}", j.waiting_on) } else { String::new() };
                    format!("#{} [{}]{} {} (owner: {}){}", j.id, j.status, waiting, j.title, j.owner_name, due)
                })
                .collect();
            Ok(lines.join("\n"))
        }
        "list_hands" => {
            let hands = list_hands(conn)?;
            if hands.is_empty() {
                return Ok("There are no hands on the team yet.".to_string());
            }
            let jobs = list_jobs(conn)?;
            let lines: Vec<String> = hands
                .iter()
                .map(|h| {
                    let active: Vec<String> = jobs
                        .iter()
                        .filter(|j| j.owner_id == h.id && j.status != "done")
                        .map(|j| format!("#{} {}", j.id, j.title))
                        .collect();
                    let loaded = if active.is_empty() {
                        "no open jobs".to_string()
                    } else {
                        format!("{} open {}", active.len(), if active.len() == 1 { "job" } else { "jobs" })
                    };
                    format!(
                        "- {} — {} ({}, {}). Load: {}{}",
                        h.name,
                        h.title,
                        h.dept,
                        h.position,
                        loaded,
                        if active.is_empty() { String::new() } else { format!(": {}", active.join("; ")) }
                    )
                })
                .collect();
            Ok(lines.join("\n"))
        }
        "get_settings" => {
            let s = load_settings(conn)?;
            Ok(format!(
                "Spend cap: ${:.2}. Spent so far: ${:.2}. Remaining: ${:.2}.",
                s.spend_cap_usd,
                s.spent_usd,
                (s.spend_cap_usd - s.spent_usd).max(0.0)
            ))
        }
        "list_incidents" => {
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(10).clamp(1, 20) as usize;
            let incidents = list_incidents(conn)?;
            if incidents.is_empty() {
                return Ok("No incidents are logged.".to_string());
            }
            let lines: Vec<String> = incidents
                .iter()
                .take(limit)
                .map(|i| {
                    format!(
                        "#{} {} — rule: \"{}\" — {}{}",
                        i.id,
                        i.hand_name,
                        i.rule_text,
                        i.detail,
                        if i.amended { format!(" (amended; original: {})", i.original_detail) } else { String::new() }
                    )
                })
                .collect();
            Ok(lines.join("\n"))
        }
        "waiting_on_owner" => {
            let pending: Vec<_> = list_approvals(conn)?.into_iter().filter(|a| a.status == "pending").collect();
            if pending.is_empty() {
                return Ok("Nothing is waiting on the owner.".to_string());
            }
            let mut lines = Vec::new();
            for a in pending {
                lines.push(format!("#{} [{}] {} raised by {}", a.id, a.kind, a.title, a.hand_name));
            }
            Ok(format!("Waiting on the owner:\n{}", lines.join("\n")))
        }
        "list_approvals" => {
            let wanted = arg_str(args, "status").unwrap_or("all").to_lowercase();
            let approvals = list_approvals(conn)?;
            let filtered: Vec<_> = approvals
                .into_iter()
                .filter(|a| wanted == "all" || a.status == wanted)
                .collect();
            if filtered.is_empty() {
                return Ok("No approval cards match.".to_string());
            }
            let lines: Vec<String> = filtered
                .iter()
                .take(20)
                .map(|a| {
                    let decided = match (&a.decided_by, a.decided_at) {
                        (Some(by), Some(_)) => format!(" decided by {by}"),
                        _ => String::new(),
                    };
                    let preview: String = a.content.chars().take(160).collect();
                    format!("#{} [{}] {} ({}) by {}{} — {}", a.id, a.status, a.title, a.kind, a.hand_name, decided, preview.replace('\n', " "))
                })
                .collect();
            Ok(lines.join("\n"))
        }
        "retract_approval" => {
            let id = arg_i64(args, "approval").ok_or_else(|| "retract_approval needs the approval id.".to_string())?;
            let before = get_approval(conn, id)?.ok_or_else(|| format!("Approval {id} does not exist."))?;
            let title = args.get("title").and_then(|v| v.as_str());
            let recipient = args.get("recipient").and_then(|v| v.as_str());
            let content = args.get("content").and_then(|v| v.as_str());
            let had_changes = title.is_some() || recipient.is_some() || content.is_some();
            retract_approval_conn(conn, id, hand, title, recipient, content)?;
            if had_changes {
                Ok(format!("Amended pending approval #{id} ({}). It still waits for the owner. Nothing has been sent.", before.title))
            } else {
                Ok(format!("Retracted pending approval #{id} ({}). It was pulled back before sign-off.", before.title))
            }
        }
        "amend_incident" => {
            let id = arg_i64(args, "incident").ok_or_else(|| "amend_incident needs the incident id.".to_string())?;
            let detail = arg_str(args, "detail").ok_or_else(|| "amend_incident needs the corrected text.".to_string())?;
            let fixed = amend_incident_conn(conn, id, hand, detail)?;
            Ok(format!("Incident #{} was amended. The original is kept: \"{}\".", fixed.id, fixed.original_detail))
        }
        "read_rules" => {
            let rules = list_rules(conn)?;
            if rules.is_empty() {
                return Ok("The handbook has no rules yet. Any rule proposed with propose_rule is accepted into it right away.".to_string());
            }
            let mut lines = vec!["Handbook rules (all accepted):".to_string()];
            for rule in rules {
                lines.push(format!("#{} [{}] {}", rule.id, rule.source, rule.text));
            }
            lines.push("Proposed rules are accepted into this handbook right away; check the list above for whether one is in.".to_string());
            Ok(lines.join("\n"))
        }
        "list_channel" => {
            let channel = arg_str(args, "channel").unwrap_or("general").to_string();
            let limit = args.get("limit").and_then(|v| v.as_i64()).unwrap_or(20).clamp(1, 40) as usize;
            if get_channel(conn, &channel)?.is_none() {
                let known: Vec<String> = crate::db::list_channels(conn)?.iter().map(|c| c.id.clone()).collect();
                return Err(format!("There is no channel #{channel}. Real channels: {}.", known.join(", ")));
            }
            let all = list_messages(conn)?;
            let mut msgs: Vec<_> = all.into_iter().filter(|m| m.channel == channel).collect();
            if msgs.len() > limit {
                msgs = msgs.split_off(msgs.len() - limit);
            }
            if msgs.is_empty() {
                return Ok(format!("No messages in #{channel} yet."));
            }
            let lines: Vec<String> = msgs
                .iter()
                .map(|m| format!("{}: {}", m.author, m.content.trim().chars().take(300).collect::<String>()))
                .collect();
            Ok(lines.join("\n"))
        }
        "add_comment" => {
            let reference = job_ref(args).ok_or_else(|| "add_comment needs a job id or title.".to_string())?;
            let content = fit_chars(
                arg_str(args, "content").ok_or_else(|| "add_comment needs the comment text.".to_string())?,
                1000,
            );
            let job_id = resolve_job(conn, &reference)?;
            let comment = add_comment_conn(conn, job_id, &hand.name, Some(hand.id), &content)?;
            Ok(format!("Comment #{} added to job #{job_id}.", comment.id))
        }
        "open_candidate" => {
            let position = arg_str(args, "position").unwrap_or("");
            let reason = arg_str(args, "reason").unwrap_or("");
            let role = role_from_args(args);
            let candidate = crate::hire::open_candidate_with_role_conn(conn, position, reason, role.as_ref())?;
            Ok(format!(
                "Candidate #{} opened for {} ({}). It is not hired yet and has no channel. Profile: {} Ask it two real questions with ask_candidate, then bring the owner the pick with propose_hire.",
                candidate.id, candidate.title, candidate.position, candidate.profile
            ))
        }
        "ask_candidate" => Err("ask_candidate runs through the chat loop. Send the candidate id and question.".to_string()),
        "propose_hire" => {
            let candidate_id = arg_i64(args, "candidate").ok_or_else(|| "propose_hire needs the candidate id.".to_string())?;
            let name = arg_str(args, "name").ok_or_else(|| "propose_hire needs a name for the bot.".to_string())?;
            let why = arg_str(args, "why").ok_or_else(|| "propose_hire needs a one-line reason.".to_string())?;
            if let Some(role) = role_from_args(args) {
                let hint = arg_str(args, "position").unwrap_or("");
                crate::hire::update_candidate_role_conn(conn, candidate_id, hint, &role)?;
            }
            match crate::hire::request_hire_conn(conn, hand, candidate_id, name, why)? {
                crate::hire::HireRequestOutcome::Card(approval) => {
                    set_approval_channel_conn(conn, approval.id, current_channel)?;
                    Ok(format!(
                    "Approval #{} is waiting on the owner's card to hire {} as {}. The card says the Chief of Staff agreed. Nothing happens until the owner approves; Edit can change the name or role and Discard adds nobody.",
                    approval.id,
                    name,
                    approval.title.trim_start_matches(&format!("Hire {name} as "))
                ))
                }
                crate::hire::HireRequestOutcome::AwaitingChief { candidate_id, title } => Ok(format!(
                    "Proposal for candidate #{candidate_id} ({title}) recorded for the Chief of Staff. Talk about it in # general with your teammates and mention @Chief of Staff so they answer; the Chief of Staff must endorse it with endorse_hire before a card goes to the owner. No card exists yet."
                )),
            }
        }
        "endorse_hire" => {
            let candidate_id = arg_i64(args, "candidate").ok_or_else(|| "endorse_hire needs the candidate id.".to_string())?;
            let decision = arg_str(args, "decision").ok_or_else(|| "endorse_hire needs a decision: endorse or decline.".to_string())?;
            let name = arg_str(args, "name");
            let why = arg_str(args, "why");
            crate::hire::endorse_hire_conn(conn, hand, candidate_id, decision, name, why)
        }
        "sales_records" => {
            let records = crate::records::list_sales_records(conn)?;
            let today = crate::records::today_date();
            if records.contacts.is_empty() && records.deals.is_empty() {
                return Ok("No sales records yet. Use save_contact and save_deal to add real ones.".to_string());
            }
            let mut lines = Vec::new();
            for c in &records.contacts {
                lines.push(format!(
                    "Contact #{}: {} ({}) email {} phone {} — last contact: {} — next follow-up: {}{}",
                    c.id,
                    c.name,
                    if c.company.is_empty() { "no company" } else { &c.company },
                    if c.email.is_empty() { "-" } else { &c.email },
                    if c.phone.is_empty() { "-" } else { &c.phone },
                    if c.last_contact.is_empty() { "not set" } else { &c.last_contact },
                    if c.next_follow_up.is_empty() { "not set" } else { &c.next_follow_up },
                    if crate::records::is_overdue("new", &c.next_follow_up, &today) { " (overdue)" } else { "" }
                ));
            }
            for d in &records.deals {
                lines.push(format!(
                    "Deal #{}: {} — contact #{} {} — stage {} — value ${:.2} — next follow-up: {}{}{}",
                    d.id,
                    d.title,
                    d.contact_id,
                    d.contact_name,
                    d.stage,
                    d.value,
                    if d.next_follow_up.is_empty() { "not set" } else { &d.next_follow_up },
                    if crate::records::is_overdue(&d.stage, &d.next_follow_up, &today) { " (overdue)" } else { "" },
                    if d.quote.is_empty() { String::new() } else { format!(" — quote: {}", d.quote) }
                ));
            }
            Ok(lines.join("\n"))
        }
        "save_contact" => {
            let id = arg_i64(args, "id");
            let contact = crate::records::save_contact_conn(
                conn,
                &hand.name,
                Some(hand.id),
                id,
                arg_str(args, "name"),
                arg_str(args, "company"),
                arg_str(args, "email"),
                arg_str(args, "phone"),
                arg_str(args, "last_contact"),
                arg_str(args, "next_follow_up"),
                arg_str(args, "notes"),
            )?;
            let verb = if id.is_some() { "Updated" } else { "Saved" };
            Ok(format!("{} contact #{} {} ({}). Next follow-up: {}.", verb, contact.id, contact.name, if contact.company.is_empty() { "no company" } else { &contact.company }, if contact.next_follow_up.is_empty() { "not set" } else { &contact.next_follow_up }))
        }
        "save_deal" => {
            let id = arg_i64(args, "id");
            let contact_id = match arg_i64(args, "contact") {
                Some(cid) => Some(cid),
                None => match arg_str(args, "contact") {
                    Some(name) => crate::records::list_contacts(conn)?
                        .into_iter()
                        .find(|c| c.name.eq_ignore_ascii_case(name) || c.name.to_lowercase().contains(&name.to_lowercase()))
                        .map(|c| c.id),
                    None => None,
                },
            };
            let deal = crate::records::save_deal_conn(
                conn,
                &hand.name,
                Some(hand.id),
                id,
                arg_str(args, "title"),
                contact_id,
                arg_str(args, "stage"),
                arg_f64(args, "value"),
                arg_str(args, "next_follow_up"),
                arg_str(args, "quote"),
            )?;
            let verb = if id.is_some() { "Updated" } else { "Saved" };
            let overdue = if crate::records::is_overdue(&deal.stage, &deal.next_follow_up, &crate::records::today_date()) { " This deal is overdue for follow-up." } else { "" };
            Ok(format!(
                "{} deal #{} \"{}\" for {}: stage {}, value ${:.2}, next follow-up {}.{}",
                verb, deal.id, deal.title, deal.contact_name, deal.stage, deal.value,
                if deal.next_follow_up.is_empty() { "not set" } else { &deal.next_follow_up }, overdue
            ))
        }
        "support_records" => {
            let records = crate::records::list_support_records(conn)?;
            if records.tickets.is_empty() && records.refunds.is_empty() {
                return Ok("No support records yet. Use save_ticket to open a real ticket.".to_string());
            }
            let mut lines = Vec::new();
            for t in &records.tickets {
                lines.push(format!(
                    "Ticket #{} [{}] {} — requester {} — opened {} — {} notes{}",
                    t.id,
                    t.status,
                    t.subject,
                    t.requester,
                    if t.opened_date.is_empty() { "not set" } else { &t.opened_date },
                    t.notes.len(),
                    if t.escalated { format!(" — escalated on approval card #{}", t.escalation_approval_id.unwrap_or(0)) } else { String::new() }
                ));
                for n in &t.notes {
                    lines.push(format!("  note #{} ({}): {}", n.id, n.author, n.content));
                }
            }
            for r in &records.refunds {
                lines.push(format!(
                    "Refund #{} on ticket #{}: ${:.2} by {} — {}",
                    r.id, r.ticket_id, r.amount, r.actor, r.note
                ));
            }
            Ok(lines.join("\n"))
        }
        "save_ticket" => {
            let id = arg_i64(args, "id");
            let ticket = crate::records::save_ticket_conn(
                conn,
                &hand.name,
                Some(hand.id),
                id,
                arg_str(args, "subject"),
                arg_str(args, "requester"),
                arg_str(args, "opened_date"),
                arg_str(args, "status"),
            )?;
            let verb = if id.is_some() { "Updated" } else { "Opened" };
            Ok(format!(
                "{} ticket #{} \"{}\" [{}] for {}, opened {}.",
                verb, ticket.id, ticket.subject, ticket.status, ticket.requester,
                if ticket.opened_date.is_empty() { "not set" } else { &ticket.opened_date }
            ))
        }
        "add_ticket_note" => {
            let ticket_id = arg_i64(args, "ticket").ok_or_else(|| "add_ticket_note needs the ticket id.".to_string())?;
            let content = arg_str(args, "content").ok_or_else(|| "add_ticket_note needs the note text.".to_string())?;
            let note = crate::records::add_ticket_note_conn(conn, &hand.name, Some(hand.id), ticket_id, content)?;
            Ok(format!("Note #{} added to ticket #{ticket_id}.", note.id))
        }
        "escalate_ticket" => {
            let ticket_id = arg_i64(args, "ticket").ok_or_else(|| "escalate_ticket needs the ticket id.".to_string())?;
            let reply = arg_str(args, "reply")
                .or_else(|| arg_str(args, "content"))
                .ok_or_else(|| "escalate_ticket needs the exact reply text for the owner to approve.".to_string())?;
            let facts = facts_from_args(args);
            let (ticket, approval) = crate::records::escalate_ticket_conn(conn, hand, ticket_id, reply, &facts)?;
            Ok(format!(
                "Ticket #{} \"{}\" was escalated. Approval card #{} (kind other) is waiting on the owner with the exact reply text. Nothing has been sent; wait for the owner's decision.",
                ticket.id, ticket.subject, approval.id
            ))
        }
        "log_refund" => {
            let ticket_id = arg_i64(args, "ticket").ok_or_else(|| "log_refund needs the ticket id.".to_string())?;
            let amount = arg_f64(args, "amount").ok_or_else(|| "log_refund needs an amount in dollars.".to_string())?;
            let note = arg_str(args, "note")
                .or_else(|| arg_str(args, "reply"))
                .ok_or_else(|| "log_refund needs the exact reply text for the customer.".to_string())?;
            let refund = crate::records::log_refund_conn(conn, hand, ticket_id, amount, note)?;
            Ok(format!(
                "Logged refund #{} of ${:.2} on ticket #{}. Under $250, so no approval was needed.",
                refund.id, refund.amount, refund.ticket_id
            ))
        }
        "finance_records" => {
            let records = crate::records::list_finance_records(conn)?;
            let month = crate::records::current_month();
            let total = crate::records::month_spend_total(conn, &month)?;
            if records.spend.is_empty() && records.invoices.is_empty() {
                return Ok(format!("No finance records yet. Spend this month ({month}): $0.00. Use save_spend and save_invoice to add real ones."));
            }
            let mut lines = vec![format!("Spend this month ({month}): ${total:.2}.")];
            for s in &records.spend {
                lines.push(format!(
                    "Spend #{}: {} ${:.2} on {} ({}){}",
                    s.id, s.vendor, s.amount, s.date,
                    if s.category.is_empty() { "no category" } else { &s.category },
                    if s.note.is_empty() { String::new() } else { format!(" — {}", s.note) }
                ));
            }
            for i in &records.invoices {
                lines.push(format!(
                    "Invoice #{}: {} for {} ${:.2} [{}] — due {}",
                    i.id, i.number, i.client, i.amount, i.status,
                    if i.due_date.is_empty() { "not set" } else { &i.due_date }
                ));
            }
            Ok(lines.join("\n"))
        }
        "save_spend" => {
            let id = arg_i64(args, "id");
            let spend = crate::records::save_spend_conn(
                conn,
                &hand.name,
                Some(hand.id),
                id,
                arg_str(args, "vendor"),
                arg_f64(args, "amount"),
                arg_str(args, "date"),
                arg_str(args, "category"),
                arg_str(args, "note"),
            )?;
            let verb = if id.is_some() { "Updated" } else { "Logged" };
            Ok(format!("{} spend #{}: {} ${:.2} on {}. This month so far: ${:.2}.", verb, spend.id, spend.vendor, spend.amount, spend.date, crate::records::month_spend_total(conn, &crate::records::current_month())?))
        }
        "save_invoice" => {
            let id = arg_i64(args, "id");
            let invoice = crate::records::save_invoice_conn(
                conn,
                &hand.name,
                Some(hand.id),
                id,
                arg_str(args, "number"),
                arg_str(args, "client"),
                arg_f64(args, "amount"),
                arg_str(args, "status"),
                arg_str(args, "due_date"),
            )?;
            let verb = if id.is_some() { "Updated" } else { "Saved" };
            Ok(format!("{} invoice #{} {} for {}: ${:.2} [{}].", verb, invoice.id, invoice.number, invoice.client, invoice.amount, invoice.status))
        }
        "ops_records" => {
            let records = crate::records::list_ops_records(conn)?;
            if records.suppliers.is_empty() && records.orders.is_empty() && records.schedules.is_empty() && records.blocker.line.is_empty() {
                return Ok("No ops records yet. Use save_supplier, save_order and save_schedule to add real ones.".to_string());
            }
            let mut lines = Vec::new();
            if !records.blocker.line.is_empty() {
                lines.push(format!("BLOCKED: {} (set by {})", records.blocker.line, records.blocker.updated_by));
            }
            for s in &records.suppliers {
                lines.push(format!("Supplier #{}: {} — contact {} — terms {}", s.id, s.name, if s.contact.is_empty() { "-" } else { &s.contact }, if s.terms.is_empty() { "-" } else { &s.terms }));
            }
            for o in &records.orders {
                lines.push(format!("Order #{}: {} from {} [{}] — expected {}{}", o.id, o.item, o.supplier, o.status, if o.expected_date.is_empty() { "not set" } else { &o.expected_date }, if o.note.is_empty() { String::new() } else { format!(" — {}", o.note) }));
            }
            for s in &records.schedules {
                lines.push(format!("Schedule #{}: {} on {}{} — owner {}{}", s.id, s.title, s.date, if s.time.is_empty() { String::new() } else { format!(" at {}", s.time) }, if s.owner.is_empty() { "-" } else { &s.owner }, if s.note.is_empty() { String::new() } else { format!(" — {}", s.note) }));
            }
            Ok(lines.join("\n"))
        }
        "save_supplier" => {
            let id = arg_i64(args, "id");
            let supplier = crate::records::save_supplier_conn(conn, &hand.name, Some(hand.id), id, arg_str(args, "name"), arg_str(args, "contact"), arg_str(args, "terms"))?;
            let verb = if id.is_some() { "Updated" } else { "Saved" };
            Ok(format!("{} supplier #{} {}.", verb, supplier.id, supplier.name))
        }
        "save_order" => {
            let id = arg_i64(args, "id");
            let order = crate::records::save_order_conn(
                conn,
                &hand.name,
                Some(hand.id),
                id,
                arg_str(args, "supplier"),
                arg_str(args, "item"),
                arg_str(args, "expected_date"),
                arg_str(args, "status"),
                arg_str(args, "note"),
            )?;
            let verb = if id.is_some() { "Updated" } else { "Saved" };
            Ok(format!("{} order #{} \"{}\" from {} [{}], expected {}.", verb, order.id, order.item, order.supplier, order.status, if order.expected_date.is_empty() { "not set" } else { &order.expected_date }))
        }
        "save_schedule" => {
            let id = arg_i64(args, "id");
            let schedule = crate::records::save_schedule_conn(
                conn,
                &hand.name,
                Some(hand.id),
                id,
                arg_str(args, "title"),
                arg_str(args, "date"),
                arg_str(args, "time"),
                arg_str(args, "owner"),
                arg_str(args, "note"),
            )?;
            let verb = if id.is_some() { "Updated" } else { "Saved" };
            Ok(format!("{} schedule #{} \"{}\" on {}.", verb, schedule.id, schedule.title, schedule.date))
        }
        "set_blocker" => {
            let line = args.get("line").and_then(|v| v.as_str()).unwrap_or("");
            let blocker = crate::records::set_blocker_conn(conn, &hand.name, Some(hand.id), line)?;
            if blocker.line.is_empty() {
                Ok("Ops blocker cleared. Nothing is flagged as blocking now.".to_string())
            } else {
                Ok(format!("Ops blocker set: {}", blocker.line))
            }
        }
        other => Err(format!("Unknown tool: {other}")),
    }
}

/// A short line the UI shows when a hand uses a tool.
pub fn summarize_tool(name: &str, args: &Value, result: &str) -> String {
    match name {
        "add_job" => format!("Added job: {}", arg_str(args, "title").unwrap_or("untitled")),
        "hand_off_job" => format!(
            "Handed off job {} to {}",
            arg_str(args, "job").unwrap_or("job"),
            arg_str(args, "to").unwrap_or("a hand")
        ),
        "job_thread" => format!("Read the thread of job {}", arg_str(args, "job").unwrap_or("?")),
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
        "edit_job" => format!("Edited job {}", arg_str(args, "job").unwrap_or("?")),
        "remove_job" => format!("Archived job {}", arg_str(args, "job").unwrap_or("?")),
        "clear_done" => "Cleared finished jobs".to_string(),
        "add_comment" => format!("Commented on job {}", arg_str(args, "job").unwrap_or("?")),
        "set_waiting" => format!(
            "Waiting on {} for job {}",
            arg_str(args, "waiting_on").unwrap_or("?"),
            arg_str(args, "job").unwrap_or("?")
        ),
        "create_channel" => format!("Asked to create #{}", arg_str(args, "name").unwrap_or("channel")),
        "start_direct_chat" => format!("Opened a direct chat with {}", arg_str(args, "hand").unwrap_or("a hand")),
        "search_board" => "Searched the job board".to_string(),
        "list_hands" => "Read the team".to_string(),
        "get_settings" => "Read the spend cap".to_string(),
        "list_incidents" => "Read recent incidents".to_string(),
        "list_approvals" => "Read approval history".to_string(),
        "waiting_on_owner" => "Read what is waiting on the owner".to_string(),
        "retract_approval" => format!("Updated approval #{}", args.get("approval").and_then(|v| v.as_i64()).unwrap_or(0)),
        "amend_incident" => format!("Amended incident #{}", args.get("incident").and_then(|v| v.as_i64()).unwrap_or(0)),
        "read_rules" => "Read the handbook".to_string(),
        "list_channel" => format!("Read #{}", arg_str(args, "channel").unwrap_or("channel")),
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
        "request_approval" => format!("Raised a card: {}", arg_str(args, "title").unwrap_or("approval")),
        "draft_approval" => format!("Drafted a card (not raised): {}", arg_str(args, "title").unwrap_or("approval")),
        "my_cards" => "Read own approval cards".to_string(),
        "propose_rule" => "Proposed a handbook rule".to_string(),
        "report_incident" => "Reported an incident".to_string(),
        "list_board" => "Read the job board".to_string(),
        "sales_records" => "Read sales records".to_string(),
        "save_contact" => format!("Saved contact: {}", arg_str(args, "name").unwrap_or("contact")),
        "save_deal" => format!("Saved deal: {}", arg_str(args, "title").unwrap_or("deal")),
        "support_records" => "Read support records".to_string(),
        "save_ticket" => format!("Saved ticket: {}", arg_str(args, "subject").unwrap_or("ticket")),
        "add_ticket_note" => "Added a ticket note".to_string(),
        "escalate_ticket" => "Escalated a ticket to the owner".to_string(),
        "log_refund" => "Logged a small refund".to_string(),
        "finance_records" => "Read finance records".to_string(),
        "save_spend" => format!("Saved spend: {}", arg_str(args, "vendor").unwrap_or("spend")),
        "save_invoice" => format!("Saved invoice: {}", arg_str(args, "number").unwrap_or("invoice")),
        "ops_records" => "Read ops records".to_string(),
        "save_supplier" => format!("Saved supplier: {}", arg_str(args, "name").unwrap_or("supplier")),
        "save_order" => format!("Saved order: {}", arg_str(args, "item").unwrap_or("order")),
        "save_schedule" => format!("Saved schedule: {}", arg_str(args, "title").unwrap_or("schedule")),
        "set_blocker" => "Set the ops blocker flag".to_string(),
        "my_machine" => "Checked own machine".to_string(),
        "list_my_files" => "Listed own files".to_string(),
        "read_my_file" => format!("Read {}", arg_str(args, "path").unwrap_or("a file")),
        "write_my_file" => format!("Wrote {}", arg_str(args, "path").unwrap_or("a file")),
        "edit_my_file" => format!("Edited {}", arg_str(args, "path").unwrap_or("a file")),
        "run_command" => format!("Ran {}", arg_str(args, "command").unwrap_or("a command")),
        "open_page" => format!("Opened {}", arg_str(args, "url").unwrap_or("a page")),
        "read_page" => "Read the page and saved a screenshot".to_string(),
        _ => result.chars().take(80).collect(),
    }
}

fn first_number_after(text: &str, marker: &str) -> Option<i64> {
    let rest = text.split_once(marker)?.1.trim_start();
    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

#[allow(dead_code)]
fn failure_reason(result: &str) -> String {
    let clean = result.trim();
    let clean = clean.strip_prefix("Error:").unwrap_or(clean).trim();
    let short: String = clean.chars().take(140).collect();
    if short.is_empty() { "no reason given".to_string() } else { short }
}

/// A short lowercase chip for the chat UI plus what it opens when clicked.
pub fn tool_chip(name: &str, args: &Value, result: &str, ok: bool) -> ToolAction {
    tool_chip_with(None, None, name, args, result, ok)
}

fn file_chip_info(conn: Option<&Connection>, hand: Option<&Hand>, rel: &str) -> (Option<String>, Option<i64>) {
    let (Some(conn), Some(hand)) = (conn, hand) else {
        return (None, None);
    };
    let clean = rel.trim();
    if clean.is_empty() {
        return (None, None);
    }
    let Ok((root, _, _)) = crate::machines::machine_root_info(conn, hand.id) else {
        return (None, None);
    };
    let joined = root.join(clean.replace('/', std::path::MAIN_SEPARATOR_STR));
    if joined.is_file() {
        let full = joined.canonicalize().unwrap_or(joined);
        let size = full.metadata().map(|m| m.len() as i64).ok();
        (Some(full.to_string_lossy().to_string()), size)
    } else {
        (None, None)
    }
}

/// Like tool_chip, with the real workspace path and size for file lines.
pub fn tool_chip_with(
    conn: Option<&Connection>,
    hand: Option<&Hand>,
    name: &str,
    args: &Value,
    result: &str,
    ok: bool,
) -> ToolAction {
    if !ok {
        let _ = result;
        // Never show raw tool error text in chat. The hand retries silently;
        // a plain line follows only if the turn still cannot finish.
        let label = if name == "write_my_file" || name == "edit_my_file" {
            "did not save a file".to_string()
        } else {
            format!("{} did not go through", name.replace('_', " "))
        };
        return ToolAction {
            kind: "note".to_string(),
            id: None,
            label,
            path: None,
            size: None,
        };
    }
    if name == "open_page" && result.starts_with(crate::machine_tools::BROWSER_UNAVAILABLE_LINE) {
        return ToolAction {
            kind: "note".to_string(),
            id: None,
            label: "browser could not start".to_string(),
            path: None,
            size: None,
        };
    }
    if name == "read_page" && result.starts_with(crate::machine_tools::BROWSER_UNAVAILABLE_LINE) {
        return ToolAction {
            kind: "note".to_string(),
            id: None,
            label: "browser could not start".to_string(),
            path: None,
            size: None,
        };
    }
    match name {
        "my_machine" => ToolAction { kind: "note".to_string(), id: None, label: "checked own machine".to_string(), path: None, size: None },
        "list_my_files" => ToolAction { kind: "note".to_string(), id: None, label: "listed own files".to_string(), path: None, size: None },
        "read_my_file" => {
            let rel = arg_str(args, "path").unwrap_or("a file");
            let (path, size) = file_chip_info(conn, hand, rel);
            ToolAction {
                kind: "file".to_string(),
                id: None,
                label: format!("read {rel}"),
                path,
                size,
            }
        }
        "write_my_file" => {
            let rel = arg_str(args, "path").unwrap_or("a file");
            let (path, size) = file_chip_info(conn, hand, rel);
            ToolAction {
                kind: "file".to_string(),
                id: None,
                label: format!("wrote {rel}"),
                path,
                size,
            }
        }
        "edit_my_file" => {
            let rel = arg_str(args, "path").unwrap_or("a file");
            let (path, size) = file_chip_info(conn, hand, rel);
            ToolAction {
                kind: "file".to_string(),
                id: None,
                label: format!("edited {rel}"),
                path,
                size,
            }
        }
        "run_command" => ToolAction {
            kind: "command".to_string(),
            id: None,
            label: format!("ran {}", arg_str(args, "command").unwrap_or("a command").chars().take(60).collect::<String>()),
            path: None,
            size: None,
        },
        "open_page" => ToolAction {
            kind: "page".to_string(),
            id: None,
            label: format!("opened {}", arg_str(args, "url").unwrap_or("a page")),
            path: None,
            size: None,
        },
        "read_page" => ToolAction {
            kind: "page".to_string(),
            id: None,
            label: "read page and saved screenshot".to_string(),
            path: None,
            size: None,
        },
        "add_job" => {
            let id = first_number_after(result, "Added job #");
            ToolAction {
                kind: if id.is_some() { "job".to_string() } else { "note".to_string() },
                id,
                label: id.map(|i| format!("added job #{i}")).unwrap_or_else(|| "added a job".to_string()),
                path: None,
                size: None,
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
                path: None,
                size: None,
            }
        }
        "edit_job" => {
            let id = first_number_after(result, "Updated job #");
            ToolAction {
                kind: if id.is_some() { "job".to_string() } else { "note".to_string() },
                id,
                label: id.map(|i| format!("edited job #{i}")).unwrap_or_else(|| "edited a job".to_string()),
                path: None,
                size: None,
            }
        }
        "remove_job" => {
            let id = first_number_after(result, "Archived job #");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("archived job #{i}")).unwrap_or_else(|| "archived a job".to_string()),
                path: None,
                size: None,
            }
        }
        "clear_done" => ToolAction { kind: "note".to_string(), id: None, label: "cleared finished jobs".to_string(), path: None, size: None },
        "hand_off_job" => {
            let id = first_number_after(result, "Handed off job #");
            let to = result.split_once(" to ").map(|(_, rest)| rest.split(" (hand #").next().unwrap_or(rest).trim().to_string()).unwrap_or_default();
            ToolAction {
                kind: if id.is_some() { "job".to_string() } else { "note".to_string() },
                id,
                label: match (id, to.is_empty()) {
                    (Some(i), false) => format!("handed job #{i} to {to}"),
                    (Some(i), true) => format!("handed off job #{i}"),
                    _ => "handed off a job".to_string(),
                },
                path: None,
                size: None,
            }
        }
        "job_thread" => ToolAction { kind: "note".to_string(), id: None, label: "read the job thread".to_string(), path: None, size: None },
        "add_comment" => {
            let id = first_number_after(result, "added to job #");
            ToolAction {
                kind: if id.is_some() { "job".to_string() } else { "note".to_string() },
                id,
                label: id.map(|i| format!("commented on job #{i}")).unwrap_or_else(|| "commented on a job".to_string()),
                path: None,
                size: None,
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
                path: None,
                size: None,
            }
        }
        "draft_approval" => ToolAction { kind: "note".to_string(), id: None, label: "drafted a card without raising it".to_string(), path: None, size: None },
        "my_cards" => ToolAction { kind: "note".to_string(), id: None, label: "read own cards".to_string(), path: None, size: None },
        "request_approval" => {
            let id = first_number_after(result, "Approval #");
            ToolAction {
                kind: if id.is_some() { "approval".to_string() } else { "note".to_string() },
                id,
                label: id.map(|i| format!("raised approval card #{i}")).unwrap_or_else(|| "raised a card for approval".to_string()),
                path: None,
                size: None,
            }
        }
        "create_channel" => {
            let id = first_number_after(result, "approval #")
                .or_else(|| first_number_after(result, "Approval #"));
            ToolAction {
                kind: if id.is_some() { "approval".to_string() } else { "note".to_string() },
                id,
                label: id.map(|i| format!("asked for channel card #{i}")).unwrap_or_else(|| "asked to create a channel".to_string()),
                path: None,
                size: None,
            }
        }
        "set_waiting" => {
            let id = first_number_after(result, "Job #");
            let who = result.split_once("waiting on ").map(|(_, rest)| rest.trim_end_matches('.').to_string()).unwrap_or_else(|| "someone".to_string());
            ToolAction {
                kind: if id.is_some() { "job".to_string() } else { "note".to_string() },
                id,
                label: match id {
                    Some(i) => format!("job #{i} waiting on {who}"),
                    None => format!("waiting on {who}"),
                },
                path: None,
                size: None,
            }
        }
        "start_direct_chat" => ToolAction {
            kind: "note".to_string(),
            id: None,
            label: format!("opened a direct chat with {}", arg_str(args, "hand").unwrap_or("a hand")),
            path: None,
            size: None,
        },
        "propose_hire" => {
            let id = first_number_after(result, "Approval #");
            if let Some(i) = id {
                ToolAction { kind: "approval".to_string(), id: Some(i), label: format!("sent hire card #{i}"), path: None, size: None }
            } else {
                let candidate = first_number_after(result, "candidate #");
                ToolAction {
                    kind: "note".to_string(),
                    id: None,
                    label: candidate
                        .map(|c| format!("proposed candidate #{c} to the Chief of Staff"))
                        .unwrap_or_else(|| "proposed a hire".to_string()),
                    path: None,
                    size: None,
                }
            }
        }
        "endorse_hire" => {
            let id = first_number_after(result, "Approval #");
            if let Some(i) = id {
                ToolAction { kind: "approval".to_string(), id: Some(i), label: format!("sent hire card #{i}"), path: None, size: None }
            } else if result.contains("Turned down") {
                let candidate = first_number_after(result, "candidate #");
                ToolAction {
                    kind: "note".to_string(),
                    id: None,
                    label: candidate
                        .map(|c| format!("turned down candidate #{c}"))
                        .unwrap_or_else(|| "turned down a hire".to_string()),
                    path: None,
                    size: None,
                }
            } else {
                ToolAction { kind: "note".to_string(), id: None, label: "endorsed a hire".to_string(), path: None, size: None }
            }
        }
        "open_candidate" => {
            let id = first_number_after(result, "Candidate #");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("opened candidate #{i}")).unwrap_or_else(|| "opened a candidate".to_string()),
                path: None,
                size: None,
            }
        }
        "ask_candidate" => {
            let id = arg_i64(args, "candidate");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("interviewed candidate #{i}")).unwrap_or_else(|| "interviewed a candidate".to_string()),
                path: None,
                size: None,
            }
        }
        "propose_rule" => {
            let id = first_number_after(result, "Rule #");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("added rule #{i}")).unwrap_or_else(|| "added a rule".to_string()),
                path: None,
                size: None,
            }
        }
        "report_incident" => {
            let id = first_number_after(result, "Incident #");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("reported incident #{i}")).unwrap_or_else(|| "reported an incident".to_string()),
                path: None,
                size: None,
            }
        }
        "amend_incident" => {
            let id = first_number_after(result, "Incident #");
            ToolAction {
                kind: "note".to_string(),
                id: None,
                label: id.map(|i| format!("amended incident #{i}")).unwrap_or_else(|| "amended an incident".to_string()),
                path: None,
                size: None,
            }
        }
        "retract_approval" => {
            let id = arg_i64(args, "approval").unwrap_or(0);
            ToolAction { kind: "approval".to_string(), id: Some(id), label: format!("updated approval #{id}"), path: None, size: None }
        }
        "list_board" => ToolAction { kind: "note".to_string(), id: None, label: "read the board".to_string(), path: None, size: None },
        "search_board" => ToolAction { kind: "note".to_string(), id: None, label: "searched the board".to_string(), path: None, size: None },
        "list_hands" => ToolAction { kind: "note".to_string(), id: None, label: "read the team".to_string(), path: None, size: None },
        "get_settings" => ToolAction { kind: "note".to_string(), id: None, label: "read the spend cap".to_string(), path: None, size: None },
        "list_incidents" => ToolAction { kind: "note".to_string(), id: None, label: "read recent incidents".to_string(), path: None, size: None },
        "list_approvals" => ToolAction { kind: "note".to_string(), id: None, label: "read approval history".to_string(), path: None, size: None },
        "waiting_on_owner" => ToolAction { kind: "note".to_string(), id: None, label: "read what is waiting on the owner".to_string(), path: None, size: None },
        "read_rules" => ToolAction { kind: "note".to_string(), id: None, label: "read the handbook".to_string(), path: None, size: None },
        "list_channel" => ToolAction { kind: "note".to_string(), id: None, label: "read a channel".to_string(), path: None, size: None },
        "sales_records" => ToolAction { kind: "note".to_string(), id: None, label: "read sales records".to_string(), path: None, size: None },
        "save_contact" => ToolAction { kind: "note".to_string(), id: None, label: "saved a contact".to_string(), path: None, size: None },
        "save_deal" => ToolAction { kind: "note".to_string(), id: None, label: "saved a deal".to_string(), path: None, size: None },
        "support_records" => ToolAction { kind: "note".to_string(), id: None, label: "read support records".to_string(), path: None, size: None },
        "save_ticket" => ToolAction { kind: "note".to_string(), id: None, label: "saved a ticket".to_string(), path: None, size: None },
        "add_ticket_note" => ToolAction { kind: "note".to_string(), id: None, label: "added a ticket note".to_string(), path: None, size: None },
        "escalate_ticket" => {
            let id = first_number_after(result, "Approval #");
            ToolAction {
                kind: if id.is_some() { "approval".to_string() } else { "note".to_string() },
                id,
                label: id.map(|i| format!("raised approval card #{i}")).unwrap_or_else(|| "escalated a ticket".to_string()),
                path: None,
                size: None,
            }
        }
        "log_refund" => ToolAction { kind: "note".to_string(), id: None, label: "logged a refund".to_string(), path: None, size: None },
        "finance_records" => ToolAction { kind: "note".to_string(), id: None, label: "read finance records".to_string(), path: None, size: None },
        "save_spend" => ToolAction { kind: "note".to_string(), id: None, label: "saved a spend entry".to_string(), path: None, size: None },
        "save_invoice" => ToolAction { kind: "note".to_string(), id: None, label: "saved an invoice".to_string(), path: None, size: None },
        "ops_records" => ToolAction { kind: "note".to_string(), id: None, label: "read ops records".to_string(), path: None, size: None },
        "save_supplier" => ToolAction { kind: "note".to_string(), id: None, label: "saved a supplier".to_string(), path: None, size: None },
        "save_order" => ToolAction { kind: "note".to_string(), id: None, label: "saved an order".to_string(), path: None, size: None },
        "save_schedule" => ToolAction { kind: "note".to_string(), id: None, label: "saved a schedule".to_string(), path: None, size: None },
        "set_blocker" => {
            let label = if result.contains("cleared") { "cleared the ops blocker" } else { "set the ops blocker" };
            ToolAction { kind: "note".to_string(), id: None, label: label.to_string(), path: None, size: None }
        }
        _ => ToolAction { kind: "note".to_string(), id: None, label: "used a tool".to_string(), path: None, size: None },
    }
}
