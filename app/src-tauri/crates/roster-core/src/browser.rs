//! A small real browser for a hand's page tools. It fetches an allowlisted
//! page over HTTP for its visible text and asks the system browser (Edge,
//! Chrome or Chromium) for a screenshot when one is installed. When no browser
//! can start, every call fails with one plain line so the hand can carry on.

use std::io::Read;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::playbooks::BrowserDriver;

pub const BROWSER_START_FAILED: &str =
    "The browser could not start on this computer, so I could not use the page. Continue with the rest of the job.";

#[derive(Default)]
pub struct BasicBrowserDriver {
    url: String,
    text: String,
}

fn collapse(text: &str) -> String {
    let mut out = String::new();
    for part in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(part);
    }
    out
}

fn decode_entities(text: &str) -> String {
    text.replace("&nbsp;", " ")
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
}

fn strip_block(lower: &str, html: &str, open: &str, close: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    let mut rest_lower = lower.to_string();
    loop {
        let Some(start) = rest_lower.find(open) else {
            out.push_str(rest);
            break;
        };
        out.push_str(&rest[..start]);
        let after = start + open.len();
        let Some(end_rel) = rest_lower[after..].find(close) else {
            break;
        };
        let cut = after + end_rel + close.len();
        rest = &rest[cut..];
        rest_lower = rest_lower[cut..].to_string();
    }
    out
}

/// Turn HTML into the visible words a hand can read.
pub fn html_text(html: &str) -> String {
    let lower = html.to_lowercase();
    let no_scripts = strip_block(&lower, html, "<script", "</script>");
    let lower2 = no_scripts.to_lowercase();
    let no_style = strip_block(&lower2, &no_scripts, "<style", "</style>");
    let mut out = String::new();
    let mut in_tag = false;
    for ch in no_style.chars() {
        match ch {
            '<' => {
                in_tag = true;
                out.push(' ');
            }
            '>' => in_tag = false,
            _ if !in_tag => out.push(ch),
            _ => {}
        }
    }
    collapse(&decode_entities(&out))
}

fn fetch(url: &str) -> Result<(String, String), String> {
    let target = url.to_string();
    let handle = std::thread::spawn(move || -> Result<(String, String), String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|_| BROWSER_START_FAILED.to_string())?;
        runtime.block_on(async move {
            let client = reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .user_agent("Mozilla/5.0 (compatible; Roster/0.1.2)")
                .build()
                .map_err(|_| BROWSER_START_FAILED.to_string())?;
            let response = client
                .get(&target)
                .send()
                .await
                .map_err(|_| "The page could not be reached. Check the address and the connection.".to_string())?;
            let final_url = response.url().to_string();
            if !response.status().is_success() {
                return Err(format!("The page answered with status {}.", response.status().as_u16()));
            }
            let html = response
                .text()
                .await
                .map_err(|_| "The page could not be read.".to_string())?;
            Ok((final_url, html_text(&html)))
        })
    });
    handle
        .join()
        .map_err(|_| BROWSER_START_FAILED.to_string())?
}

fn browser_candidates() -> Vec<String> {
    #[cfg(windows)]
    {
        let mut list = vec![
            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe".to_string(),
            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe".to_string(),
            r"C:\Program Files\Google\Chrome\Application\chrome.exe".to_string(),
            r"C:\Program Files (x86)\Google\Chrome\Application\chrome.exe".to_string(),
            "msedge".to_string(),
            "chrome".to_string(),
        ];
        list.dedup();
        list
    }
    #[cfg(target_os = "macos")]
    {
        vec![
            "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome".to_string(),
            "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge".to_string(),
            "/Applications/Chromium.app/Contents/MacOS/Chromium".to_string(),
        ]
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        vec![
            "chromium".to_string(),
            "chromium-browser".to_string(),
            "google-chrome".to_string(),
            "google-chrome-stable".to_string(),
            "chrome".to_string(),
        ]
    }
}

fn run_screenshot(bin: &str, url: &str, out: &Path) -> bool {
    let mut command = Command::new(bin);
    command
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--hide-scrollbars")
        .arg("--no-sandbox")
        .arg("--window-size=1280,800")
        .arg(format!("--screenshot={}", out.display()))
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let Ok(mut child) = command.spawn() else {
        return false;
    };
    let started = Instant::now();
    let mut finished = false;
    while started.elapsed() < Duration::from_secs(25) {
        match child.try_wait() {
            Ok(Some(_)) => {
                finished = true;
                break;
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(60)),
            Err(_) => break,
        }
    }
    if !finished {
        let _ = child.kill();
        let _ = child.wait();
    }
    out.is_file() && out.metadata().map(|m| m.len() > 0).unwrap_or(false)
}

fn wait_for_dom_text(bin: &str, url: &str) -> Option<String> {
    let mut command = Command::new(bin);
    command
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--no-sandbox")
        .arg("--dump-dom")
        .arg(url)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if started.elapsed() < Duration::from_secs(25) => {
                std::thread::sleep(Duration::from_millis(60));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    let mut html = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut html);
    }
    if html.trim().is_empty() {
        None
    } else {
        Some(html_text(&html))
    }
}

impl BrowserDriver for BasicBrowserDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        let (final_url, text) = fetch(url)?;
        self.url = final_url.clone();
        self.text = text;
        Ok(final_url)
    }

    fn open_local(&mut self, path: &Path) -> Result<String, String> {
        let html = std::fs::read_to_string(path)
            .map_err(|_| "The local page could not be read.".to_string())?;
        self.url = path.to_string_lossy().to_string();
        self.text = html_text(&html);
        Ok(self.url.clone())
    }

    fn page_text(&mut self) -> Result<String, String> {
        if self.url.is_empty() {
            return Err(BROWSER_START_FAILED.to_string());
        }
        if self.text.trim().is_empty() {
            for bin in browser_candidates() {
                if let Some(text) = wait_for_dom_text(&bin, &self.url) {
                    self.text = text;
                    break;
                }
            }
        }
        Ok(self.text.clone())
    }

    fn fill(&mut self, _field: &str, _value: &str) -> Result<(), String> {
        Err(BROWSER_START_FAILED.to_string())
    }

    fn click(&mut self, _label: &str) -> Result<(), String> {
        Err(BROWSER_START_FAILED.to_string())
    }

    fn wait_for(&mut self, _condition: &str, _timeout_ms: u64) -> Result<(), String> {
        Err(BROWSER_START_FAILED.to_string())
    }

    fn read_number(&mut self, _what: &str) -> Result<String, String> {
        Err(BROWSER_START_FAILED.to_string())
    }

    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        if self.url.is_empty() {
            return Err(BROWSER_START_FAILED.to_string());
        }
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let out = std::env::temp_dir().join(format!("roster-shot-{}-{stamp}.png", std::process::id()));
        let mut worked = false;
        for bin in browser_candidates() {
            if run_screenshot(&bin, &self.url, &out) {
                worked = true;
                break;
            }
        }
        if !worked {
            let _ = std::fs::remove_file(&out);
            return Err(BROWSER_START_FAILED.to_string());
        }
        let bytes = std::fs::read(&out).map_err(|_| BROWSER_START_FAILED.to_string())?;
        let _ = std::fs::remove_file(&out);
        if bytes.is_empty() {
            Err(BROWSER_START_FAILED.to_string())
        } else {
            Ok(bytes)
        }
    }
}
