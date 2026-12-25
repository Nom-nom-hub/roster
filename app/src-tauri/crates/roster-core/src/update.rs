use std::path::Path;
use std::time::Duration;

use serde_json::Value;

use crate::models::UpdateInfo;

pub const RELEASES_API: &str = "https://api.github.com/repos/Nom-nom-hub/roster/releases/latest";
pub const RELEASES_LIST_API: &str = "https://api.github.com/repos/Nom-nom-hub/roster/releases?per_page=20";
pub const RELEASES_PAGE: &str = "https://github.com/Nom-nom-hub/roster/releases";
pub const RELEASE_DOWNLOAD_PREFIX: &str = "https://github.com/Nom-nom-hub/roster/releases/download/";

/// One plain line shown when a downloaded setup file does not match the
/// SHA-256 listed in the release notes. The file is deleted and never run.
pub const UPDATE_MISMATCH_LINE: &str = "The update download did not match the checksum. Nothing changed.";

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
        setup_sha256: None,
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

/// Read the SHA-256 line for one release asset from the release notes. The
/// release job writes lines like `SHA-256 (Roster_0.1.8_x64-setup.exe): <hex>`.
pub fn sha256_for_asset(notes: &str, asset_name: &str) -> Option<String> {
    let needle = asset_name.trim().to_lowercase();
    if needle.is_empty() {
        return None;
    }
    for line in notes.lines() {
        let lower = line.to_lowercase();
        if !lower.contains(&needle) {
            continue;
        }
        let mut run = String::new();
        for ch in line.chars() {
            if ch.is_ascii_hexdigit() {
                run.push(ch.to_ascii_lowercase());
                if run.len() > 64 {
                    run.clear();
                }
            } else {
                if run.len() == 64 {
                    return Some(run);
                }
                run.clear();
            }
        }
        if run.len() == 64 {
            return Some(run);
        }
    }
    None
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
    let setup_sha256 = match (&setup_name, &notes) {
        (Some(name), Some(notes)) => sha256_for_asset(notes, name),
        _ => None,
    };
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
            let message = if setup_url.is_none() {
                format!(
                    "Update available: v{latest} (you are on v{current_version}). The release has no Windows setup file; download from the release page."
                )
            } else if setup_sha256.is_none() {
                format!(
                    "Update available: v{latest} (you are on v{current_version}). The release lists no SHA-256 for its setup file; download from the release page."
                )
            } else {
                format!("Update available: v{latest} (you are on v{current_version}).")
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
    result.setup_sha256 = setup_sha256;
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

/// SHA-256 of a byte slice as lowercase hex. Kept local so the app does not
/// need another dependency and the same code runs in tests on every platform.
pub fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = data.to_vec();
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in msg.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([chunk[i * 4], chunk[i * 4 + 1], chunk[i * 4 + 2], chunk[i * 4 + 3]]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

/// Check a downloaded setup file against the SHA-256 from the release notes.
/// On a mismatch the file is deleted and the plain mismatch line is returned,
/// so the installer is never run.
pub fn verify_downloaded_update(path: &Path, expected_sha256: &str) -> Result<(), String> {
    let bytes = std::fs::read(path).map_err(|e| format!("Could not read the update file: {e}"))?;
    let actual = sha256_hex(&bytes);
    if !expected_sha256.trim().eq_ignore_ascii_case(&actual) {
        let _ = std::fs::remove_file(path);
        return Err(UPDATE_MISMATCH_LINE.to_string());
    }
    Ok(())
}

/// Download the setup exe from a release asset URL into `dest`. Only GitHub
/// release download URLs from this repo are accepted.
pub async fn download_update_file(url: &str, dest: &Path) -> Result<u64, String> {
    download_update_file_with_prefix(url, dest, RELEASE_DOWNLOAD_PREFIX).await
}

/// Same as `download_update_file`, with the allowed URL prefix passed in so
/// tests can serve a fake release from a local address.
pub async fn download_update_file_with_prefix(url: &str, dest: &Path, allowed_prefix: &str) -> Result<u64, String> {
    let url = url.trim();
    let lower = url.to_lowercase();
    if !lower.starts_with(&allowed_prefix.to_lowercase()) || !lower.ends_with(".exe") {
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
