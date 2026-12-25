pub mod backup;
pub mod browser;
pub mod chat;
pub mod db;
pub mod hire;
pub mod machine_tools;
pub mod machines;
pub mod models;
pub mod playbooks;
pub mod positions;
pub mod provider;
pub mod records;
pub mod starters;
pub mod tools;
pub mod update;

pub use chat::{
    is_local_endpoint, mentioned_hands, pick_responders, pick_responders_with, send_message,
    send_message_with_driver, send_message_with_recipients, EventSink, SharedBrowser, MAX_HAND_REPLIES,
};
pub use db::*;
pub use models::*;
pub use positions::{position_views, ALL_TOOLS, POSITIONS};
pub use provider::{chat_endpoint, ChatProvider, OpenAiCompat};
pub use starters::*;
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
