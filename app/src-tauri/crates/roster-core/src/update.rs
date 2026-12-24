use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::models::UpdateInfo;

pub const RELEASES_API: &str = "https://api.github.com/repos/Nom-nom-hub/roster/releases/latest";
pub const RELEASES_LIST_API: &str = "https://api.github.com/repos/Nom-nom-hub/roster/releases?per_page=20";
pub const RELEASES_PAGE: &str = "https://github.com/Nom-nom-hub/roster/releases";
pub const RELEASE_DOWNLOAD_PREFIX: &str = "https://github.com/Nom-nom-hub/roster/releases/download/";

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

fn info(status: &str, current: &str, latest: Option<String>, url: Option<String>, message: String) -> UpdateInfo {
    UpdateInfo {
        status: status.to_string(),
        current_version: current.to_string(),
        latest_version: latest,
        url,
        notes: None,
        setup_url: None,
        setup_name: None,
        portable_url: None,
        portable: false,
        message,
    }
}

/// True when Roster is running from the portable exe (no uninstaller beside it
/// and not inside an installed app folder). Non-Windows builds are never marked
/// portable for the update flow.
#[cfg(windows)]
pub fn is_portable_build() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    if let Some(parent) = exe.parent() {
        if parent.join("uninstall.exe").exists() {
            return false;
        }
    }
    let path = exe.to_string_lossy().to_lowercase();
    !(path.contains("\\appdata\\local\\roster\\") || path.contains("\\program files"))
}

#[cfg(not(windows))]
pub fn is_portable_build() -> bool {
    false
}

/// Find the Windows setup exe and the portable exe in a GitHub release.
fn assets_from_release(body: &Value) -> (Option<String>, Option<String>, Option<String>) {
    let mut setup_url = None;
    let mut setup_name = None;
    let mut portable_url = None;
    if let Some(assets) = body.get("assets").and_then(|a| a.as_array()) {
        for asset in assets {
            let Some(name) = asset.get("name").and_then(|n| n.as_str()) else {
                continue;
            };
            let Some(url) = asset.get("browser_download_url").and_then(|u| u.as_str()) else {
                continue;
            };
            let lower = name.to_lowercase();
            if lower.contains("portable") && lower.ends_with(".exe") {
                if portable_url.is_none() {
                    portable_url = Some(url.to_string());
                }
                continue;
            }
            if lower.ends_with(".exe") && (lower.contains("setup") || lower.contains("installer")) {
                if setup_url.is_none() || lower.contains("x64") {
                    setup_url = Some(url.to_string());
                    setup_name = Some(name.to_string());
                }
            }
        }
    }
    (setup_url, setup_name, portable_url)
}

/// Read a GitHub release JSON payload into an UpdateInfo. Pure so tests and the
/// live check use the same parsing.
pub fn parse_release(current_version: &str, body: &Value) -> UpdateInfo {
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
    let notes = body
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty());
    let (setup_url, setup_name, portable_url) = assets_from_release(body);
    let mut result = if tag.is_empty() {
        info(
            "none",
            current_version,
            None,
            Some(url),
            format!("Update check: no version tag found. You are on v{current_version}."),
        )
    } else {
        let latest = tag.trim_start_matches(['v', 'V']).to_string();
        if is_newer(&latest, current_version) {
            let message = if setup_url.is_some() {
                format!("Update available: v{latest} (you are on v{current_version}).")
            } else {
                format!(
                    "Update available: v{latest} (you are on v{current_version}). The release has no Windows setup file; download from the release page."
                )
            };
            info("available", current_version, Some(latest), Some(url), message)
        } else {
            info(
                "current",
                current_version,
                Some(latest.clone()),
                Some(url),
                format!("Update check: v{current_version} is the latest version."),
            )
        }
    };
    result.notes = notes;
    result.setup_url = setup_url;
    result.setup_name = setup_name;
    result.portable_url = portable_url;
    result.portable = is_portable_build();
    result
}

/// Read a GitHub releases list into one UpdateInfo. The update notes combine
/// every stable release between the installed version and the latest one, so
/// the chip and dialog say what changed since this copy was installed.
pub fn parse_releases(current_version: &str, body: &Value) -> UpdateInfo {
    let Some(list) = body.as_array() else {
        return parse_release(current_version, body);
    };
    let stable = |release: &&Value| {
        release.get("draft").and_then(|v| v.as_bool()) != Some(true)
            && release.get("prerelease").and_then(|v| v.as_bool()) != Some(true)
    };
    let Some(latest) = list.iter().find(stable) else {
        return info(
            "none",
            current_version,
            None,
            Some(RELEASES_PAGE.to_string()),
            format!("Update check: no release published yet. You are on v{current_version}."),
        );
    };
    let mut result = parse_release(current_version, latest);
    if result.status == "available" {
        let mut notes: Vec<String> = Vec::new();
        for release in list.iter().filter(stable) {
            let tag = release
                .get("tag_name")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .trim()
                .trim_start_matches(['v', 'V']);
            if tag.is_empty() || !is_newer(tag, current_version) {
                continue;
            }
            let text = release
                .get("body")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty());
            if let Some(text) = text {
                notes.push(format!("v{tag}\n{text}"));
            }
        }
        if !notes.is_empty() {
            result.notes = Some(notes.join("\n\n"));
        }
    }
    result
}

/// Check a releases endpoint for a newer version of the app. Never fails hard:
/// the result always carries a message the UI can show.
pub async fn check_update_from_url(current_version: &str, api_url: &str) -> UpdateInfo {
    let client = match reqwest::Client::builder().timeout(Duration::from_secs(6)).build() {
        Ok(c) => c,
        Err(error) => {
            return info(
                "error",
                current_version,
                None,
                None,
                format!("Could not check for updates: {error}"),
            )
        }
    };
    let response = client
        .get(api_url)
        .header("User-Agent", format!("Roster/{current_version}"))
        .header("Accept", "application/vnd.github+json")
        .send()
        .await;
    let response = match response {
        Ok(r) => r,
        Err(_) => {
            return info(
                "error",
                current_version,
                None,
                Some(RELEASES_PAGE.to_string()),
                format!("Update check: offline. You are on v{current_version}."),
            )
        }
    };
    if response.status().as_u16() == 404 {
        return info(
            "none",
            current_version,
            None,
            Some(RELEASES_PAGE.to_string()),
            format!("Update check: no release published yet. You are on v{current_version}."),
        );
    }
    if !response.status().is_success() {
        return info(
            "error",
            current_version,
            None,
            Some(RELEASES_PAGE.to_string()),
            format!(
                "Update check failed (HTTP {}). You are on v{current_version}.",
                response.status().as_u16()
            ),
        );
    }
    let body: Value = match response.json().await {
        Ok(v) => v,
        Err(_) => {
            return info(
                "error",
                current_version,
                None,
                Some(RELEASES_PAGE.to_string()),
                format!("Update check got an unexpected reply. You are on v{current_version}."),
            )
        }
    };
    parse_releases(current_version, &body)
}

/// Check GitHub Releases for a newer version of the app. Reads the releases
/// list so the notes cover every version since the installed one.
pub async fn check_update(current_version: &str) -> UpdateInfo {
    check_update_from_url(current_version, RELEASES_LIST_API).await
}

/// Download the setup exe from a release asset URL into `dest`. Only GitHub
/// release download URLs from this repo are accepted.
pub async fn download_update_file(url: &str, dest: &Path) -> Result<u64, String> {
    let url = url.trim();
    if !url.starts_with(RELEASE_DOWNLOAD_PREFIX) || !url.to_lowercase().ends_with(".exe") {
        return Err("The update link is not a Roster release setup file.".to_string());
    }
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(300))
        .build()
        .map_err(|e| format!("Could not prepare the download: {e}"))?;
    let response = client
        .get(url)
        .header("User-Agent", format!("Roster/{}", crate::APP_VERSION))
        .send()
        .await
        .map_err(|e| format!("Could not download the update: {e}"))?;
    if !response.status().is_success() {
        return Err(format!("The update download failed (HTTP {}).", response.status().as_u16()));
    }
    let bytes = response
        .bytes()
        .await
        .map_err(|e| format!("The update download stopped: {e}"))?;
    if bytes.len() < 1024 {
        return Err("The downloaded update file is too small to be the installer.".to_string());
    }
    if let Some(parent) = dest.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("Could not prepare the update folder: {e}"))?;
    }
    std::fs::write(dest, &bytes).map_err(|e| format!("Could not save the update file: {e}"))?;
    Ok(bytes.len() as u64)
}
