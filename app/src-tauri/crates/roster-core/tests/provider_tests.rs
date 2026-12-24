use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use roster_core::provider::{parse_sse_line, ChatRequest, ChatProvider, OpenAiCompat, ProviderEvent, SseParser, WireMessage};
use roster_core::*;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio_util::sync::CancellationToken;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn temp_company() -> std::path::PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    let dir = std::env::temp_dir().join(format!(
        "roster-provider-test-{}-{}-{}",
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

struct MockResponse {
    status: &'static str,
    content_type: &'static str,
    parts: Vec<String>,
    delay_ms: u64,
}

impl MockResponse {
    fn sse(parts: Vec<String>, delay_ms: u64) -> Self {
        MockResponse {
            status: "200 OK",
            content_type: "text/event-stream",
            parts,
            delay_ms,
        }
    }
}

async fn read_full_request(socket: &mut tokio::net::TcpStream) -> String {
    let mut data = Vec::new();
    let mut buf = [0u8; 4096];
    let mut header_end = None;
    let mut content_length = 0usize;
    loop {
        let n = match socket.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => n,
        };
        data.extend_from_slice(&buf[..n]);
        if header_end.is_none() {
            if let Some(pos) = data.windows(4).position(|w| w == b"\r\n\r\n") {
                header_end = Some(pos + 4);
                let head = String::from_utf8_lossy(&data[..pos]).to_lowercase();
                for line in head.lines() {
                    if let Some(rest) = line.strip_prefix("content-length:") {
                        content_length = rest.trim().parse().unwrap_or(0);
                    }
                }
            }
        }
        if let Some(end) = header_end {
            if data.len() >= end + content_length {
                break;
            }
        }
    }
    String::from_utf8_lossy(&data).to_string()
}

/// Tiny scripted HTTP server. Each accepted connection gets the next response.
async fn spawn_mock(responses: Vec<MockResponse>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for response in responses {
            let Ok((mut socket, _)) = listener.accept().await else {
                return;
            };
            let _ = read_full_request(&mut socket).await;
            let body: Vec<u8> = response.parts.concat().into_bytes();
            let head = format!(
                "HTTP/1.1 {}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                response.status,
                response.content_type,
                body.len()
            );
            if socket.write_all(head.as_bytes()).await.is_err() {
                continue;
            }
            let mut offset = 0usize;
            for part in &response.parts {
                if socket.write_all(part.as_bytes()).await.is_err() {
                    break;
                }
                offset += part.len();
                let _ = socket.flush().await;
                if response.delay_ms > 0 {
                    tokio::time::sleep(Duration::from_millis(response.delay_ms)).await;
                }
            }
            let _ = offset;
            let _ = socket.shutdown().await;
        }
    });
    format!("http://{addr}/v1")
}

fn data(value: serde_json::Value) -> String {
    format!("data: {}\n\n", value)
}

#[test]
fn sse_parser_reads_text_tool_calls_usage_and_done() {
    let mut parser = SseParser::new();
    let mut events = Vec::new();
    events.extend(parser.push(b": keep-alive\n\n"));
    events.extend(parser.push(b"data: {\"choices\":[{\"delta\":{\"content\":\"Hel\"}}]}\n"));
    events.extend(parser.push(b"data: {\"choices\":[{\"delta\":{\"content\":\"lo\"}}]}\n\n"));
    events.extend(parser.push(
        b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_1\",\"type\":\"function\",\"function\":{\"name\":\"add_job\",\"arguments\":\"{\\\"title\\\":\"}}]}}]}\n\n",
    ));
    events.extend(parser.push(
        b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"function\":{\"arguments\":\"\\\"Sort the inbox\\\"}\"}}]}}]}\n\n",
    ));
    events.extend(parser.push(b"data: {\"choices\":[],\"usage\":{\"prompt_tokens\":12,\"completion_tokens\":5}}\n\n"));
    events.extend(parser.push(b"data: [DONE]\n\n"));
    assert_eq!(
        events,
        vec![
            ProviderEvent::Delta("Hel".to_string()),
            ProviderEvent::Delta("lo".to_string()),
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: Some("call_1".to_string()),
                name: Some("add_job".to_string()),
                arguments: Some("{\"title\":".to_string()),
            },
            ProviderEvent::ToolCallDelta {
                index: 0,
                id: None,
                name: None,
                arguments: Some("\"Sort the inbox\"}".to_string()),
            },
            ProviderEvent::Usage {
                input_tokens: 12,
                output_tokens: 5,
            },
            ProviderEvent::Done,
        ]
    );

    // A split across chunks still parses. A final line without a newline is flushed.
    let mut split = SseParser::new();
    assert!(split.push(b"data: {\"choices\":[{\"delta\":{\"con").is_empty());
    let events = split.push(b"tent\":\"ok\"}}]}");
    assert!(events.is_empty());
    let tail = split.finish();
    assert_eq!(tail, vec![ProviderEvent::Delta("ok".to_string())]);

    // Error frames inside a 200 stream are surfaced.
    assert_eq!(
        parse_sse_line("data: {\"error\":{\"message\":\"model not found\"}}"),
        vec![ProviderEvent::Error("model not found".to_string())]
    );
}

#[tokio::test]
async fn openai_adapter_streams_from_an_endpoint() {
    let mock = spawn_mock(vec![MockResponse::sse(
        vec![
            data(serde_json::json!({"choices":[{"delta":{"role":"assistant","content":"Hel"}}]})),
            data(serde_json::json!({"choices":[{"delta":{"content":"lo"}}]})),
            data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_9","type":"function","function":{"name":"move_job","arguments":"{\"job\":1,"}}]}}]})),
            data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"status\":\"doing\"}"}}]}}]})),
            data(serde_json::json!({"choices":[],"usage":{"prompt_tokens":20,"completion_tokens":7}})),
            "data: [DONE]\n\n".to_string(),
        ],
        5,
    )])
    .await;

    let provider = OpenAiCompat::new(&mock, "sk-test-key");
    let request = ChatRequest {
        model: "test-model".to_string(),
        messages: vec![WireMessage::user("Hello")],
        tools: vec![serde_json::json!({"type":"function","function":{"name":"move_job","parameters":{"type":"object"}}})],
    };
    let events: Vec<ProviderEvent> = provider.stream_chat(request, CancellationToken::new()).collect().await;
    assert_eq!(events[0], ProviderEvent::Delta("Hel".to_string()));
    assert_eq!(events[1], ProviderEvent::Delta("lo".to_string()));
    assert_eq!(
        events[2],
        ProviderEvent::ToolCallDelta {
            index: 0,
            id: Some("call_9".to_string()),
            name: Some("move_job".to_string()),
            arguments: Some("{\"job\":1,".to_string()),
        }
    );
    assert_eq!(
        events[3],
        ProviderEvent::ToolCallDelta {
            index: 0,
            id: None,
            name: None,
            arguments: Some("\"status\":\"doing\"}".to_string()),
        }
    );
    assert_eq!(
        events[4],
        ProviderEvent::Usage {
            input_tokens: 20,
            output_tokens: 7,
        }
    );
    assert_eq!(events.last(), Some(&ProviderEvent::Done));
}

#[tokio::test]
async fn openai_adapter_reports_bad_key_bad_endpoint_and_dead_host_clearly() {
    let mock = spawn_mock(vec![
        MockResponse {
            status: "401 Unauthorized",
            content_type: "application/json",
            parts: vec!["{\"error\":{\"message\":\"Incorrect API key provided\"}}".to_string()],
            delay_ms: 0,
        },
        MockResponse {
            status: "404 Not Found",
            content_type: "application/json",
            parts: vec!["{\"error\":{\"message\":\"model not found\"}}".to_string()],
            delay_ms: 0,
        },
    ])
    .await;
    let provider = OpenAiCompat::new(&mock, "sk-wrong");
    let request = || ChatRequest {
        model: "nope".to_string(),
        messages: vec![WireMessage::user("Hi")],
        tools: vec![],
    };
    let events: Vec<ProviderEvent> = provider.stream_chat(request(), CancellationToken::new()).collect().await;
    match events.last() {
        Some(ProviderEvent::Error(message)) => assert!(message.contains("rejected the API key"), "{message}"),
        other => panic!("expected an auth error, got {other:?}"),
    }
    let events: Vec<ProviderEvent> = provider.stream_chat(request(), CancellationToken::new()).collect().await;
    match events.last() {
        Some(ProviderEvent::Error(message)) => assert!(message.contains("base URL"), "{message}"),
        other => panic!("expected a not-found error, got {other:?}"),
    }

    // A port with nothing listening gives a readable error, not a panic.
    let dead = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let dead_addr = dead.local_addr().unwrap();
    drop(dead);
    let provider = OpenAiCompat::new(&format!("http://{dead_addr}/v1"), "sk-test");
    let events: Vec<ProviderEvent> = provider.stream_chat(request(), CancellationToken::new()).collect().await;
    match events.last() {
        Some(ProviderEvent::Error(message)) => assert!(message.contains("Could not reach the provider"), "{message}"),
        other => panic!("expected a connection error, got {other:?}"),
    }
}

#[tokio::test]
async fn openai_adapter_stops_when_cancelled() {
    let mock = spawn_mock(vec![MockResponse::sse(
        vec![
            data(serde_json::json!({"choices":[{"delta":{"content":"first"}}]})),
            data(serde_json::json!({"choices":[{"delta":{"content":"second"}}]})),
            "data: [DONE]\n\n".to_string(),
        ],
        1200,
    )])
    .await;
    let provider = OpenAiCompat::new(&mock, "sk-test");
    let cancel = CancellationToken::new();
    let request = ChatRequest {
        model: "m".to_string(),
        messages: vec![WireMessage::user("Hi")],
        tools: vec![],
    };
    let mut stream = provider.stream_chat(request, cancel.clone());
    let first = stream.next().await;
    assert_eq!(first, Some(ProviderEvent::Delta("first".to_string())));
    let started = Instant::now();
    cancel.cancel();
    let rest: Vec<ProviderEvent> = stream.collect().await;
    assert!(started.elapsed() < Duration::from_millis(600), "cancel must not wait for the server");
    assert!(rest.is_empty(), "no events after stop, got {rest:?}");
}

fn collect_events() -> (Arc<Mutex<Vec<ChatEvent>>>, EventSink) {
    let store = Arc::new(Mutex::new(Vec::new()));
    let clone = store.clone();
    let sink: EventSink = Arc::new(move |event| {
        clone.lock().unwrap().push(event);
    });
    (store, sink)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chat_streams_reply_and_runs_tool_calls_against_a_real_http_endpoint() {
    let dir = temp_company();
    create_company(&dir, "Acme Studio", "Brand design", "Invoices").unwrap();
    hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();

    let tool_call = data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_1","type":"function","function":{"name":"add_job","arguments":"{\"title\":\"Call the"}}]}}]}));
    let tool_call_2 = data(serde_json::json!({"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":" supplier\"}"}}]}}]}));
    let mock = spawn_mock(vec![
        MockResponse::sse(vec![tool_call, tool_call_2, "data: [DONE]\n\n".to_string()], 0),
        MockResponse::sse(
            vec![
                data(serde_json::json!({"choices":[{"delta":{"content":"Done. "}}]})),
                data(serde_json::json!({"choices":[{"delta":{"content":"I put it on the board."}}]})),
                data(serde_json::json!({"choices":[],"usage":{"prompt_tokens":100,"completion_tokens":20}})),
                "data: [DONE]\n\n".to_string(),
            ],
            0,
        ),
    ])
    .await;

    let input = SettingsInput {
        base_url: mock,
        model: "house-model".to_string(),
        api_key: String::new(),
        spend_cap_usd: 5.0,
        price_in_per_mtok: 0.0,
        price_out_per_mtok: 0.0,
    };
    save_settings(&dir, &input).unwrap();

    let (events, sink) = collect_events();
    send_message(
        dir.clone(),
        "general".to_string(),
        "Please add a job to call the supplier.".to_string(),
        "req-1".to_string(),
        sink,
        CancellationToken::new(),
    )
    .await;

    let events = events.lock().unwrap().clone();
    let delta_text: String = events
        .iter()
        .filter_map(|e| match e {
            ChatEvent::Delta { text, .. } => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(delta_text, "Done. I put it on the board.");
    assert!(events.iter().any(|e| matches!(e, ChatEvent::TurnStart { hand_name, .. } if hand_name == "Mara Chen")));
    assert!(events.iter().any(|e| matches!(e, ChatEvent::Tool { summary, .. } if summary.contains("Call the supplier"))));
    assert!(events.iter().any(|e| matches!(e, ChatEvent::Refresh)));
    assert!(matches!(events.last(), Some(ChatEvent::Done { request_id }) if request_id == "req-1"));

    let state = load_state(&dir).unwrap();
    // The tool call really created the job with Mara as its single owner.
    assert_eq!(state.jobs.len(), 1);
    assert_eq!(state.jobs[0].title, "Call the supplier");
    assert_eq!(state.jobs[0].status, "open");
    assert_eq!(state.jobs[0].owner_name, "Mara Chen");
    // Both the user message and the streamed reply are saved.
    assert_eq!(state.messages.len(), 2);
    assert_eq!(state.messages[0].role, "user");
    assert_eq!(state.messages[0].author, "the owner");
    assert_eq!(state.messages[1].role, "hand");
    assert_eq!(state.messages[1].content, "Done. I put it on the board.");
    assert_eq!(state.messages[1].channel, "general");
    assert!(state.settings.spent_usd >= 0.0);
    let _ = std::fs::remove_dir_all(&dir);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn chat_refuses_to_call_without_key_cap_or_hands() {
    let dir = temp_company();
    create_company(&dir, "Acme Studio", "Brand design", "Invoices").unwrap();

    // No hands yet.
    let (events, sink) = collect_events();
    send_message(dir.clone(), "general".to_string(), "Hello?".to_string(), "r0".to_string(), sink, CancellationToken::new()).await;
    let list = events.lock().unwrap().clone();
    assert!(list.iter().any(|e| matches!(e, ChatEvent::Error { message, .. } if message.contains("No hands yet"))));

    hire_hand(&dir, "Mara Chen", "chief-of-staff", "").unwrap();

    // No API key for a hosted provider: error, no network call.
    let (events, sink) = collect_events();
    send_message(dir.clone(), "general".to_string(), "Hello?".to_string(), "r1".to_string(), sink, CancellationToken::new()).await;
    let list = events.lock().unwrap().clone();
    assert!(list.iter().any(|e| matches!(e, ChatEvent::Error { message, .. } if message.contains("No API key"))));
    assert!(list.iter().all(|e| !matches!(e, ChatEvent::TurnStart { .. })));

    // Spend cap reached: error, no network call.
    let input = SettingsInput {
        base_url: "https://api.openai.com/v1".to_string(),
        model: "gpt-4o-mini".to_string(),
        api_key: "sk-test".to_string(),
        spend_cap_usd: 1.0,
        price_in_per_mtok: 1000.0,
        price_out_per_mtok: 0.0,
    };
    save_settings(&dir, &input).unwrap();
    let conn = open_db(&dir).unwrap();
    record_usage_conn(&conn, 1_000_000, 0).unwrap();
    drop(conn);
    let (events, sink) = collect_events();
    send_message(dir.clone(), "general".to_string(), "Hello?".to_string(), "r2".to_string(), sink, CancellationToken::new()).await;
    let list = events.lock().unwrap().clone();
    assert!(list.iter().any(|e| matches!(e, ChatEvent::Error { message, .. } if message.contains("Spend cap reached"))));
    assert!(list.iter().all(|e| !matches!(e, ChatEvent::TurnStart { .. })));

    // Every user message was still saved; no fake hand reply was ever created.
    let state = load_state(&dir).unwrap();
    assert_eq!(state.messages.len(), 3);
    assert!(state.messages.iter().all(|m| m.role == "user"));
    let _ = std::fs::remove_dir_all(&dir);
}
