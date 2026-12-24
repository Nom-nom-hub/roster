use std::time::Duration;

use serde_json::Value;

use crate::models::UpdateInfo;

pub const RELEASES_API: &str = "https://api.github.com/repos/Nom-nom-hub/roster/releases/latest";
pub const RELEASES_PAGE: &str = "https://github.com/Nom-nom-hub/roster/releases";

/// Compare two dotted version strings ("v0.1.0" vs "0.2.0"). Returns true when
/// `candidate` is newer than `current`.
pub fn is_newer(candidate: &str, current: &str) -> bool {
    fn parts(v: &str) -> Vec<u64> {
        v.trim()
            .trim_start_matches(['v', 'V'])
            .split(|c: char| !c.is_ascii_digit())
            .filter(|s| !s.is_empty())
            .map(|s| s.parse::<u64>().unwrap_or(0))
            .collect()
    }
    let a = parts(candidate);
    let b = parts(current);
    for i in 0..a.len().max(b.len()) {
        let x = a.get(i).copied().unwrap_or(0);
        let y = b.get(i).copied().unwrap_or(0);
        if x != y {
            return x > y;
        }
    }
    false
}

/// Check GitHub Releases for a newer version of the app. Never fails hard:
/// the result always carries a message the UI can show at startup.
pub async fn check_update(current_version: &str) -> UpdateInfo {
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(6)).build() {
        Ok(c) => c,
        Err(error) => {
            return UpdateInfo {
                status: "error".to_string(),
                current_version: current_version.to_string(),
                latest_version: None,
                url: None,
                message: format!("Could not check for updates: {error}"),
            }
        }
    };
    let response = client
        .get(RELEASES_API)
        .header("User-Agent", format!("Roster/{current_version}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await;
    let response = match response {
        Ok(r) => r,
        Err(_) => {
            return UpdateInfo {
                status: "error".to_string(),
                current_version: current_version.to_string(),
                latest_version: None,
                url: Some(RELEASES_PAGE.to_string()),
                message: format!("Update check: offline. You are on v{current_version}."),
            }
        }
    };
    if response.status().as_u16() == 404 {
        return UpdateInfo {
            status: "none".to_string(),
            current_version: current_version.to_string(),
            latest_version: None,
            url: Some(RELEASES_PAGE.to_string()),
            message: format!("Update check: no release published yet. You are on v{current_version}."),
        };
    }
    if !response.status().is_success() {
        return UpdateInfo {
            status: "error".to_string(),
            current_version: current_version.to_string(),
            latest_version: None,
            url: Some(RELEASES_PAGE.to_string()),
            message: format!("Update check failed (HTTP {}). You are on v{current_version}.", response.status().as_u16()),
        };
    }
    let body: Value = match response.json().await {
        Ok(v) => v,
        Err(_) => {
            return UpdateInfo {
                status: "error".to_string(),
                current_version: current_version.to_string(),
                latest_version: None,
                url: Some(RELEASES_PAGE.to_string()),
                message: format!("Update check got an unexpected reply. You are on v{current_version}."),
            }
        }
    };
    let tag = body
        .get("tag_name")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .trim()
        .to_string();
    let url = body
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| RELEASES_PAGE.to_string());
    if tag.is_empty() {
        return UpdateInfo {
            status: "none".to_string(),
            current_version: current_version.to_string(),
            latest_version: None,
            url: Some(url),
            message: format!("Update check: no version tag found. You are on v{current_version}."),
        };
    }
    let latest = tag.trim_start_matches(['v', 'V']).to_string();
    if is_newer(&latest, current_version) {
        UpdateInfo {
            status: "available".to_string(),
            current_version: current_version.to_string(),
            latest_version: Some(latest.clone()),
            url: Some(url),
            message: format!("Update available: v{latest} (you are on v{current_version})."),
        }
    } else {
        UpdateInfo {
            status: "current".to_string(),
            current_version: current_version.to_string(),
            latest_version: Some(latest.clone()),
            url: Some(url),
            message: format!("Update check: v{current_version} is the latest version."),
        }
    }
}
