pub mod browser;
pub mod chat;
pub mod db;
pub mod docs;
pub mod models;
pub mod playbook;
pub mod positions;
pub mod provider;
pub mod schedule;
pub mod tools;
pub mod update;

pub use browser::{find_browser_executable, launch_browser, BoxFuture, BrowserSession};
pub use chat::{is_local_endpoint, mentioned_hands, pick_responders, send_message, EventSink};
pub use db::*;
pub use docs::{list_docs, list_inbox, DocInfo, InboxItem};
pub use models::*;
pub use playbook::{delete_playbook, get_run, resume_run, save_playbook, start_run, BrowserDriver, RunNotify};
pub use positions::{position_views, POSITIONS};
pub use provider::{chat_endpoint, ChatProvider, OpenAiCompat};
pub use schedule::{add_schedule_conn, delete_schedule_conn, list_schedules_conn, parse_rule, ScheduleRule};
pub use update::check_update;

/// Version of the desktop app. Kept in one place for the update check and About.
pub const APP_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Run the Settings "Test" button against the given settings.
pub async fn test_provider(base_url: &str, api_key: &str, model: &str) -> TestResult {
    let base_url = base_url.trim();
    let model = model.trim();
    if base_url.is_empty() {
        return TestResult {
            ok: false,
            message: "Enter the model provider base URL first.".to_string(),
            reply: String::new(),
            model: model.to_string(),
            latency_ms: 0,
        };
    }
    if model.is_empty() {
        return TestResult {
            ok: false,
            message: "Enter a model name first.".to_string(),
            reply: String::new(),
            model: model.to_string(),
            latency_ms: 0,
        };
    }
    if api_key.trim().is_empty() && !is_local_endpoint(base_url) {
        return TestResult {
            ok: false,
            message: "Paste your API key first. Local endpoints do not need one.".to_string(),
            reply: String::new(),
            model: model.to_string(),
            latency_ms: 0,
        };
    }
    OpenAiCompat::new(base_url, api_key).test(model).await
}
