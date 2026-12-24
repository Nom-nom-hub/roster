use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use futures_util::StreamExt;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

use crate::db::{
    hand_allows_tool, insert_message, list_hands, list_jobs, list_messages, list_rules,
    load_settings, open_db, record_usage_conn,
};
use crate::models::{ChatEvent, Company, Hand, Message, Settings};
use crate::provider::{ChatProvider, ChatRequest, OpenAiCompat, ProviderEvent, ToolCall, WireMessage};
use crate::tools::{dispatch_tool, summarize_tool};

pub type EventSink = Arc<dyn Fn(ChatEvent) + Send + Sync>;

const MAX_TOOL_ROUNDS: usize = 4;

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

/// Find the hands named with @mentions in a message.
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
    for hand in hands {
        let handles = hand_handles(hand);
        if tokens.iter().any(|t| handles.iter().any(|h| h == t)) && !picked.iter().any(|p| p.id == hand.id) {
            picked.push(hand.clone());
        }
    }
    picked
}

/// Decide which hands answer a message in a channel.
/// A hand channel goes to that hand. In # general, @mentions pick the hands;
/// without a mention the Chief of Staff answers, or else the first hand hired.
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

fn system_prompt(folder: &Path, hand: &Hand, channel: &str, hands: &[Hand]) -> String {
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
    out.push_str(&format!(
        "You are {}, the {} at {}.\nTeck is the founder and CEO. You work for Teck.\n\n",
        hand.name, hand.title, company.name
    ));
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
    out.push_str(&format!("\nTools on your record: {}\n", hand.tools.join(", ")));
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
    for job in &jobs {
        out.push_str(&format!("- #{} [{}] {} (owner: {})\n", job.id, job.status, job.title, job.owner_name));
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
        }
    }
    out.push_str(
        "\nHow you work:\n\
- Be brief, warm and concrete. Plain text only, no markdown headings.\n\
- Use your tools to change anything: jobs, approvals, handbook rules and incidents. Never say you did something unless a tool call did it.\n\
- Anything that would leave the app (an email, a message to a customer, a payment, a post) MUST go through request_approval with the exact full content and the recipient. Teck sees the exact text and approves, edits or discards it. Nothing is sent without approval.\n\
- If a handbook rule or a sign-off rule was broken, call report_incident right away with what happened.\n\
- If you are unsure about a fact, a number or a client detail, say so and ask Teck. Do not guess.\n",
    );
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
) -> TurnOutcome {
    let model = if hand.model.trim().is_empty() {
        settings.model.clone()
    } else {
        hand.model.clone()
    };
    let provider = OpenAiCompat::new(&settings.base_url, &settings.api_key);
    let tools = crate::tools::tool_specs(&hand.tools);
    let mut messages = match history_messages(folder, channel, hand) {
        Ok(history) => {
            let mut list = vec![WireMessage {
                role: "system".to_string(),
                content: Some(system_prompt(folder, hand, channel, hands)),
                tool_calls: None,
                tool_call_id: None,
            }];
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
            };
        }
    };

    sink(ChatEvent::TurnStart {
        request_id: request_id.to_string(),
        hand_id: hand.id,
        hand_name: hand.name.clone(),
    });

    let mut full_text = String::new();
    let mut errored = false;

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

        if let Some(error) = stream_error {
            let trimmed = full_text.trim();
            if !trimmed.is_empty() {
                if let Ok(message) = with_db(folder, |conn| {
                    insert_message(conn, channel, "hand", &hand.name, Some(hand.id), trimmed)
                }) {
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
            sink(ChatEvent::Error {
                request_id: request_id.to_string(),
                message: error,
            });
            return TurnOutcome {
                stopped: false,
                errored: true,
            };
        }

        if calls.is_empty() {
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
            let result = with_db(folder, |conn| dispatch_tool(conn, hand, &call.function.name, &args));
            let (content, summary) = match result {
                Ok(text) => {
                    let summary = summarize_tool(&call.function.name, &args, &text);
                    (text, summary)
                }
                Err(error) => (
                    format!("Error: {error}"),
                    format!("{} failed: {error}", call.function.name),
                ),
            };
            sink(ChatEvent::Tool {
                request_id: request_id.to_string(),
                hand_name: hand.name.clone(),
                summary,
            });
            messages.push(WireMessage::tool(call.id.clone(), content));
        }
        sink(ChatEvent::Refresh);
    }

    if cancel.is_cancelled() {
        let trimmed = full_text.trim();
        if !trimmed.is_empty() {
            if let Ok(message) = with_db(folder, |conn| {
                insert_message(conn, channel, "hand", &hand.name, Some(hand.id), trimmed)
            }) {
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
        };
    }
    match with_db(folder, |conn| {
        insert_message(conn, channel, "hand", &hand.name, Some(hand.id), &trimmed)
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
    match saved {
        Ok(message) => sink(ChatEvent::Message {
            request_id: request_id.clone(),
            message,
        }),
        Err(error) => {
            sink(ChatEvent::Error {
                request_id: request_id.clone(),
                message: error,
            });
            sink(ChatEvent::Done { request_id });
            return;
        }
    }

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

    let mut stopped = false;
    for hand in &responders {
        if cancel.is_cancelled() {
            stopped = true;
            break;
        }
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
            hand,
            &channel,
            &request_id,
            &sink,
            &cancel,
            &settings,
            &hands,
        )
        .await;
        if outcome.stopped {
            stopped = true;
            break;
        }
        if outcome.errored {
            break;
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
