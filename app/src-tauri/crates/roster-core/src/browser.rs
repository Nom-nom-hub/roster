//! The hand browser: an allowlist, a launcher for a local Chromium-based
//! browser (Edge on Windows), and a small Chrome DevTools Protocol client
//! that drives it: navigate, read, click, type, scroll, wait, screenshot,
//! live screencast frames, user takeover and teach-mode recording.

use std::collections::HashMap;
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use serde_json::{json, Value};
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio_tungstenite::tungstenite::Message;

pub type BoxFuture<T> = Pin<Box<dyn Future<Output = T> + Send>>;

/* ------------------------------------------------------------------ allowlist */

/// Normalize a domain the user typed: strip scheme, path, port, a leading
/// "www." and lower-case it. Returns None when nothing usable is left.
pub fn normalize_domain(input: &str) -> Option<String> {
    let mut text = input.trim().to_lowercase();
    if text.is_empty() {
        return None;
    }
    if let Some(pos) = text.find("://") {
        text = text[pos + 3..].to_string();
    }
    let cut = text.find(|c| c == '/' || c == '?' || c == '#').unwrap_or(text.len());
    text.truncate(cut);
    if let Some(pos) = text.rfind('@') {
        text = text[pos + 1..].to_string();
    }
    if !text.starts_with('[') {
        if let Some(pos) = text.rfind(':') {
            if text[pos + 1..].chars().all(|c| c.is_ascii_digit()) && !text[pos + 1..].is_empty() {
                text.truncate(pos);
            }
        }
    }
    let text = text.trim_start_matches("www.").trim_matches('.').to_string();
    if text.is_empty() || !text.contains('.') && text != "localhost" {
        // Allow plain hostnames such as an intranet server or localhost.
        if text.is_empty() || text.contains(' ') {
            return None;
        }
    }
    Some(text)
}

/// The host of an http(s) URL, normalized, or None for any other URL.
pub fn host_of(url: &str) -> Result<String, String> {
    let parsed = url::Url::parse(url.trim()).map_err(|_| format!("\"{url}\" is not a valid web address."))?;
    match parsed.scheme() {
        "http" | "https" => {}
        other => return Err(format!("Only http and https pages can open in the hand browser (got {other}).")),
    }
    let host = parsed.host_str().ok_or_else(|| format!("\"{url}\" has no site name."))?;
    let host = host.to_lowercase();
    Ok(host.trim_start_matches("www.").to_string())
}

fn domain_matches(host: &str, domain: &str) -> bool {
    host == domain || host.ends_with(&format!(".{domain}"))
}

/// The allowlist refusal. Returns a readable error when the URL is not on the
/// allowlist. A site on the list also covers its subdomains.
pub fn check_allowed(allowlist: &[String], url: &str) -> Result<String, String> {
    let host = host_of(url)?;
    let domains: Vec<String> = allowlist.iter().filter_map(|d| normalize_domain(d)).collect();
    if domains.iter().any(|d| domain_matches(&host, d)) {
        return Ok(host);
    }
    if domains.is_empty() {
        Err(format!(
            "Refused: {host} is not on the allowlist. The allowlist is empty, so the hand browser cannot open any site yet. Add {host} in the hand browser screen."
        ))
    } else {
        Err(format!(
            "Refused: {host} is not on the allowlist. Add {host} in the hand browser screen to let a hand open it."
        ))
    }
}

/* -------------------------------------------------------------- browser find */

fn path_candidates(name: &str) -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path) {
        let full = dir.join(name);
        if full.is_file() {
            return Some(full);
        }
    }
    None
}

/// Find a local Chromium-based browser to drive. ROSTER_BROWSER wins, then
/// Edge and Chrome on Windows, then common names on Linux and macOS, then a
/// Playwright download in the home folder.
pub fn find_browser_executable() -> Option<PathBuf> {
    if let Ok(custom) = std::env::var("ROSTER_BROWSER") {
        let p = PathBuf::from(custom.trim());
        if p.is_file() {
            return Some(p);
        }
    }
    let mut fixed: Vec<PathBuf> = Vec::new();
    #[cfg(target_os = "windows")]
    {
        for var in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(var) {
                let base = PathBuf::from(base);
                fixed.push(base.join("Microsoft").join("Edge").join("Application").join("msedge.exe"));
                fixed.push(base.join("Google").join("Chrome").join("Application").join("chrome.exe"));
            }
        }
    }
    #[cfg(target_os = "macos")]
    {
        fixed.push(PathBuf::from("/Applications/Google Chrome.app/Contents/MacOS/Google Chrome"));
        fixed.push(PathBuf::from("/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge"));
        fixed.push(PathBuf::from("/Applications/Chromium.app/Contents/MacOS/Chromium"));
    }
    for p in fixed {
        if p.is_file() {
            return Some(p);
        }
    }
    for name in [
        "chromium",
        "chromium-browser",
        "google-chrome",
        "google-chrome-stable",
        "microsoft-edge",
        "microsoft-edge-stable",
        "chrome-headless-shell",
        "chrome",
    ] {
        if let Some(p) = path_candidates(name) {
            return Some(p);
        }
    }
    if let Ok(home) = std::env::var("HOME").or_else(|_| std::env::var("USERPROFILE")) {
        let cache = PathBuf::from(home).join(".cache").join("ms-playwright");
        if let Ok(entries) = std::fs::read_dir(&cache) {
            for entry in entries.flatten() {
                for rel in [
                    "chrome-headless-shell-linux64/chrome-headless-shell",
                    "chrome-linux64/chrome",
                    "chrome-linux/chrome",
                ] {
                    let p = entry.path().join(rel);
                    if p.is_file() {
                        return Some(p);
                    }
                }
            }
        }
    }
    None
}

fn free_port() -> Result<u16, String> {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Could not find a free local port for the browser: {e}"))?;
    listener.local_addr().map(|a| a.port()).map_err(|e| format!("Could not read the browser port: {e}"))
}

/* -------------------------------------------------------------------- CDP */

#[derive(Clone)]
pub struct CdpHandle {
    out: mpsc::UnboundedSender<String>,
    pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>>,
    next: Arc<AtomicU64>,
    events: broadcast::Sender<Value>,
}

impl CdpHandle {
    /// Connect to one page target over its DevTools WebSocket.
    pub async fn connect(ws_url: &str) -> Result<CdpHandle, String> {
        let (ws, _) = tokio_tungstenite::connect_async(ws_url)
            .await
            .map_err(|e| format!("Could not connect to the browser's debug port: {e}"))?;
        let (mut write, mut read) = ws.split();
        let (out, mut out_rx) = mpsc::unbounded_channel::<String>();
        let pending: Arc<Mutex<HashMap<u64, oneshot::Sender<Result<Value, String>>>>> = Arc::new(Mutex::new(HashMap::new()));
        let (events, _) = broadcast::channel::<Value>(512);
        let pending_read = pending.clone();
        let events_read = events.clone();
        tokio::spawn(async move {
            while let Some(text) = out_rx.recv().await {
                if write.send(Message::Text(text.into())).await.is_err() {
                    break;
                }
            }
        });
        tokio::spawn(async move {
            while let Some(message) = read.next().await {
                let Ok(message) = message else { break };
                let text = match message {
                    Message::Text(t) => t.to_string(),
                    Message::Binary(b) => String::from_utf8_lossy(&b).to_string(),
                    Message::Close(_) => break,
                    _ => continue,
                };
                let Ok(value) = serde_json::from_str::<Value>(&text) else { continue };
                if let Some(id) = value.get("id").and_then(|v| v.as_u64()) {
                    if let Some(tx) = pending_read.lock().unwrap().remove(&id) {
                        let outcome = if let Some(error) = value.get("error") {
                            Err(error.get("message").and_then(|m| m.as_str()).unwrap_or("The browser rejected the command.").to_string())
                        } else {
                            Ok(value.get("result").cloned().unwrap_or(Value::Null))
                        };
                        let _ = tx.send(outcome);
                    }
                } else {
                    let _ = events_read.send(value);
                }
            }
            let mut map = pending_read.lock().unwrap();
            for (_, tx) in map.drain() {
                let _ = tx.send(Err("The browser connection closed.".to_string()));
            }
        });
        Ok(CdpHandle {
            out,
            pending,
            next: Arc::new(AtomicU64::new(1)),
            events,
        })
    }

    pub fn subscribe(&self) -> broadcast::Receiver<Value> {
        self.events.subscribe()
    }

    pub async fn call(&self, method: &str, params: Value) -> Result<Value, String> {
        let id = self.next.fetch_add(1, Ordering::SeqCst);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().unwrap().insert(id, tx);
        let payload = json!({ "id": id, "method": method, "params": params });
        if self.out.send(payload.to_string()).is_err() {
            self.pending.lock().unwrap().remove(&id);
            return Err("The browser connection is closed.".to_string());
        }
        match tokio::time::timeout(Duration::from_secs(30), rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("The browser connection closed.".to_string()),
            Err(_) => {
                self.pending.lock().unwrap().remove(&id);
                Err(format!("The browser did not answer {method} in time."))
            }
        }
    }
}

/* ------------------------------------------------------------- agent script */

/// Helper functions evaluated in the page before every action. Selectors are
/// plain CSS, or `text=Some label` to find a clickable element by its text.
pub const AGENT_JS: &str = r#"(function(){
  var r = window.__roster || {};
  r.find = function(sel){
    if (!sel) return null;
    if (sel.indexOf('text=') === 0) {
      var want = sel.slice(5).trim().toLowerCase();
      if (!want) return null;
      var all = Array.prototype.slice.call(document.querySelectorAll('a,button,[role=button],input[type=submit],input[type=button],label,li,td,th,summary,span,div'));
      var pick = function(list){ list.sort(function(a,b){ return ((a.innerText||a.value||'').length) - ((b.innerText||b.value||'').length); }); return list[0] || null; };
      var exact = all.filter(function(e){ return ((e.innerText||e.value||'') || '').trim().toLowerCase() === want; });
      if (exact.length) return pick(exact);
      var partial = all.filter(function(e){ return ((e.innerText||e.value||'') || '').trim().toLowerCase().indexOf(want) !== -1; });
      return pick(partial);
    }
    try { return document.querySelector(sel); } catch (e) { return null; }
  };
  r.click = function(sel){
    var el = r.find(sel);
    if (!el) return 'missing';
    try { el.scrollIntoView({block:'center'}); } catch (e) {}
    if (el.tagName === 'SELECT') { el.focus(); }
    el.click();
    return 'ok';
  };
  r.typeText = function(sel, text){
    var el = r.find(sel);
    if (!el) return 'missing';
    try { el.scrollIntoView({block:'center'}); } catch (e) {}
    el.focus();
    var proto = el.tagName === 'TEXTAREA' ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
    var desc = Object.getOwnPropertyDescriptor(proto, 'value');
    if (el.isContentEditable) { el.innerText = text; }
    else if (desc && desc.set) { desc.set.call(el, text); }
    else { el.value = text; }
    el.dispatchEvent(new Event('input', {bubbles:true}));
    el.dispatchEvent(new Event('change', {bubbles:true}));
    return 'ok';
  };
  r.scroll = function(amount){ window.scrollBy(0, amount); return window.scrollY; };
  r.has = function(sel){ return !!r.find(sel); };
  r.text = function(){ return document.body ? document.body.innerText : ''; };
  r.title = function(){ return document.title || ''; };
  window.__roster = r;
})();"#;

/// Injected into every page while teach mode is on. It reports clicks and
/// field changes through the `rosterRecord` DevTools binding.
pub const RECORDER_JS: &str = r#"(function(){
  if (window.__rosterRecorder) return;
  window.__rosterRecorder = true;
  function cssPath(el){
    if (!el || el.nodeType !== 1) return '';
    if (el.id) return '#' + (window.CSS && CSS.escape ? CSS.escape(el.id) : el.id);
    var parts = [];
    while (el && el.nodeType === 1 && el.tagName !== 'BODY' && parts.length < 8) {
      var tag = el.tagName.toLowerCase();
      if (el.name && (el.tagName === 'INPUT' || el.tagName === 'TEXTAREA' || el.tagName === 'SELECT')) { return tag + '[name="' + el.name + '"]'; }
      var parent = el.parentElement;
      var index = 1;
      if (parent) {
        var kids = parent.children;
        for (var i = 0; i < kids.length; i++) { if (kids[i] === el) break; if (kids[i].tagName === el.tagName) index++; }
      }
      parts.unshift(tag + ':nth-of-type(' + index + ')');
      el = parent;
    }
    return parts.join(' > ');
  }
  function labelOf(el){ return ((el.innerText || el.value || el.getAttribute('aria-label') || el.getAttribute('placeholder') || '') + '').trim().slice(0, 80); }
  function selectorFor(el){
    var t = labelOf(el);
    var clicky = el.tagName === 'A' || el.tagName === 'BUTTON' || el.getAttribute('role') === 'button' || (el.tagName === 'INPUT' && (el.type === 'submit' || el.type === 'button'));
    if (clicky && t && t.length <= 40 && t.indexOf('\n') === -1) return 'text=' + t;
    return cssPath(el);
  }
  function send(ev){ try { if (window.rosterRecord) window.rosterRecord(JSON.stringify(ev)); } catch (e) {} }
  document.addEventListener('click', function(e){
    var t = e.target;
    var el = t && t.closest ? t.closest('a,button,[role=button],input[type=submit],input[type=button],summary,[onclick]') : null;
    if (!el) return;
    send({kind:'click', selector: selectorFor(el), text: labelOf(el), url: location.href});
  }, true);
  document.addEventListener('change', function(e){
    var el = e.target;
    if (!el || !el.tagName) return;
    if (el.tagName !== 'INPUT' && el.tagName !== 'TEXTAREA' && el.tagName !== 'SELECT') return;
    if (el.type === 'submit' || el.type === 'button' || el.type === 'hidden') return;
    send({kind:'type', selector: selectorFor(el), value: String(el.value || ''), text: labelOf(el), url: location.href});
  }, true);
})();"#;

/* --------------------------------------------------------------- session */

pub struct BrowserSession {
    pub handle: CdpHandle,
    pub child: tokio::process::Child,
    pub profile_dir: PathBuf,
    pub executable: PathBuf,
    pub current_url: String,
    pub title: String,
}

impl BrowserSession {
    pub async fn eval(&self, expression: &str) -> Result<Value, String> {
        let result = self
            .handle
            .call("Runtime.evaluate", json!({ "expression": expression, "returnByValue": true, "awaitPromise": true }))
            .await?;
        if let Some(details) = result.get("exceptionDetails") {
            let text = details
                .get("exception")
                .and_then(|e| e.get("description"))
                .and_then(|d| d.as_str())
                .unwrap_or("The page script failed.");
            return Err(text.to_string());
        }
        Ok(result.get("result").and_then(|r| r.get("value")).cloned().unwrap_or(Value::Null))
    }

    async fn ensure_agent(&self) -> Result<(), String> {
        self.eval(AGENT_JS).await.map(|_| ())
    }

    /// Open a URL after the allowlist check. Waits for the page to load.
    pub async fn navigate(&mut self, url: &str, allowlist: &[String]) -> Result<String, String> {
        let host = check_allowed(allowlist, url)?;
        let _ = self.handle.call("Page.enable", json!({})).await;
        let _ = self.handle.call("Runtime.enable", json!({})).await;
        self.handle
            .call("Page.navigate", json!({ "url": url.trim() }))
            .await
            .map_err(|e| format!("Could not open {url}: {e}"))?;
        let mut ready = false;
        for _ in 0..100 {
            tokio::time::sleep(Duration::from_millis(150)).await;
            if let Ok(Value::String(state)) = self.eval("document.readyState").await {
                if state == "complete" || state == "interactive" {
                    ready = true;
                    break;
                }
            }
        }
        if !ready {
            return Err(format!("{host} took too long to load. The page may be slow or blocked."));
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
        let _ = self.ensure_agent().await;
        self.current_url = self
            .eval("location.href")
            .await
            .ok()
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .unwrap_or_else(|| url.trim().to_string());
        self.title = self
            .eval("document.title")
            .await
            .ok()
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .unwrap_or_default();
        Ok(host)
    }

    /// Read the visible text of the page, capped so a prompt stays small.
    pub async fn read_page(&self) -> Result<String, String> {
        self.ensure_agent().await?;
        let text = self.eval("window.__roster.text()").await?;
        let mut body = text.as_str().unwrap_or("").trim().to_string();
        body = body.replace("\n\n\n", "\n\n");
        if body.chars().count() > 6000 {
            body = body.chars().take(6000).collect::<String>() + "\n… (page cut off)";
        }
        let title = self.eval("document.title").await.ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default();
        let url = self.eval("location.href").await.ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default();
        Ok(format!("Page: {title}\nURL: {url}\n\n{body}"))
    }

    pub async fn click(&self, selector: &str) -> Result<(), String> {
        self.ensure_agent().await?;
        let expr = format!("window.__roster.click({})", js_str(selector));
        let outcome = self.eval(&expr).await?;
        if outcome.as_str() == Some("ok") {
            tokio::time::sleep(Duration::from_millis(300)).await;
            Ok(())
        } else {
            let url = self.eval("location.href").await.ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default();
            Err(format!("Nothing on the page matches {selector}. The page is at {url}."))
        }
    }

    pub async fn type_text(&self, selector: &str, text: &str) -> Result<(), String> {
        self.ensure_agent().await?;
        let expr = format!("window.__roster.typeText({}, {})", js_str(selector), js_str(text));
        let outcome = self.eval(&expr).await?;
        if outcome.as_str() == Some("ok") {
            Ok(())
        } else {
            let url = self.eval("location.href").await.ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default();
            Err(format!("Nothing on the page matches {selector}. The page is at {url}."))
        }
    }

    pub async fn scroll(&self, amount: i64) -> Result<(), String> {
        self.ensure_agent().await?;
        self.eval(&format!("window.__roster.scroll({amount})")).await?;
        Ok(())
    }

    /// Wait until a selector matches or the page text contains `target`.
    pub async fn wait_for(&self, target: &str, timeout_ms: u64) -> Result<(), String> {
        self.ensure_agent().await?;
        let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms.max(500));
        loop {
            let found = if let Some(text) = target.strip_prefix("text=") {
                let expr = format!("window.__roster.text().toLowerCase().indexOf({}) !== -1", js_str(&text.trim().to_lowercase()));
                self.eval(&expr).await.ok().and_then(|v| v.as_bool()).unwrap_or(false)
            } else {
                let expr = format!("window.__roster.has({})", js_str(target));
                self.eval(&expr).await.ok().and_then(|v| v.as_bool()).unwrap_or(false)
            };
            if found {
                return Ok(());
            }
            if std::time::Instant::now() >= deadline {
                return Err(format!("Waited {}s for {target} but it never appeared on the page.", timeout_ms / 1000));
            }
            tokio::time::sleep(Duration::from_millis(250)).await;
        }
    }

    pub async fn screenshot(&self) -> Result<Vec<u8>, String> {
        let result = self
            .handle
            .call("Page.captureScreenshot", json!({ "format": "png", "captureBeyondViewport": false }))
            .await?;
        let data = result.get("data").and_then(|v| v.as_str()).ok_or_else(|| "The browser returned no screenshot.".to_string())?;
        base64::engine::general_purpose::STANDARD
            .decode(data)
            .map_err(|e| format!("The screenshot could not be read: {e}"))
    }

    pub async fn page_url(&self) -> String {
        self.eval("location.href").await.ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default()
    }

    pub async fn page_title(&self) -> String {
        self.eval("document.title").await.ok().and_then(|v| v.as_str().map(|s| s.to_string())).unwrap_or_default()
    }

    pub async fn set_viewport(&self, width: u32, height: u32) {
        let _ = self
            .handle
            .call(
                "Emulation.setDeviceMetricsOverride",
                json!({ "width": width, "height": height, "deviceScaleFactor": 1, "mobile": false }),
            )
            .await;
    }

    pub async fn start_screencast(&self) -> Result<(), String> {
        self.handle
            .call("Page.startScreencast", json!({ "format": "jpeg", "quality": 62, "maxWidth": 1100, "maxHeight": 760, "everyNthFrame": 2 }))
            .await
            .map(|_| ())
    }

    pub async fn stop_screencast(&self) {
        let _ = self.handle.call("Page.stopScreencast", json!({})).await;
    }

    pub async fn ack_frame(&self, session_id: &Value) {
        let _ = self.handle.call("Page.screencastFrameAck", json!({ "sessionId": session_id })).await;
    }

    /* ------------------------------------------------------------ takeover */

    pub async fn takeover_click(&self, x: f64, y: f64) -> Result<(), String> {
        self.handle
            .call("Input.dispatchMouseEvent", json!({ "type": "mouseMoved", "x": x, "y": y }))
            .await?;
        self.handle
            .call("Input.dispatchMouseEvent", json!({ "type": "mousePressed", "x": x, "y": y, "button": "left", "clickCount": 1 }))
            .await?;
        self.handle
            .call("Input.dispatchMouseEvent", json!({ "type": "mouseReleased", "x": x, "y": y, "button": "left", "clickCount": 1 }))
            .await?;
        Ok(())
    }

    pub async fn takeover_type(&self, text: &str) -> Result<(), String> {
        self.handle.call("Input.insertText", json!({ "text": text })).await.map(|_| ())
    }

    pub async fn takeover_key(&self, key: &str) -> Result<(), String> {
        let (code, vk) = match key {
            "Enter" => ("Enter", 13),
            "Backspace" => ("Backspace", 8),
            "Tab" => ("Tab", 9),
            "Escape" => ("Escape", 27),
            "ArrowDown" => ("ArrowDown", 40),
            "ArrowUp" => ("ArrowUp", 38),
            other => return Err(format!("The hand browser does not know the key {other}.")),
        };
        let text = if key == "Enter" { "\r" } else { "" };
        self.handle
            .call("Input.dispatchKeyEvent", json!({ "type": "rawKeyDown", "key": key, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk }))
            .await?;
        if !text.is_empty() {
            self.handle.call("Input.dispatchKeyEvent", json!({ "type": "char", "text": text, "key": key })).await?;
        }
        self.handle
            .call("Input.dispatchKeyEvent", json!({ "type": "keyUp", "key": key, "code": code, "windowsVirtualKeyCode": vk, "nativeVirtualKeyCode": vk }))
            .await?;
        Ok(())
    }

    /* ----------------------------------------------------------- recorder */

    pub async fn start_recording(&self) -> Result<(), String> {
        self.handle.call("Runtime.enable", json!({})).await?;
        let _ = self.handle.call("Runtime.addBinding", json!({ "name": "rosterRecord" })).await;
        self.handle
            .call("Page.addScriptToEvaluateOnNewDocument", json!({ "source": RECORDER_JS }))
            .await?;
        self.eval(RECORDER_JS).await?;
        Ok(())
    }

    pub async fn stop(&mut self) {
        let _ = self.stop_screencast().await;
        let _ = self.handle.call("Browser.close", json!({})).await;
        let _ = self.child.kill().await;
    }
}

fn js_str(input: &str) -> String {
    serde_json::to_string(input).unwrap_or_else(|_| "\"\"".to_string())
}

/// Launch a local Chromium-based browser with a private profile folder under
/// the company folder, then attach to its first page target.
pub async fn launch_browser(executable: &Path, profile_dir: &Path, start_url: &str) -> Result<BrowserSession, String> {
    tokio::fs::create_dir_all(profile_dir)
        .await
        .map_err(|e| format!("Could not create the browser profile folder: {e}"))?;
    let port = free_port()?;
    let mut cmd = tokio::process::Command::new(executable);
    cmd.arg(format!("--remote-debugging-port={port}"))
        .arg(format!("--user-data-dir={}", profile_dir.display()))
        .arg("--no-first-run")
        .arg("--no-default-browser-check")
        .arg("--disable-background-networking")
        .arg("--disable-sync")
        .arg("--disable-translate")
        .arg("--disable-features=Translate,msEdgeFirstRunExperience,msEdgeSidebarV2")
        .arg("--remote-allow-origins=*")
        .arg("--window-size=1280,820")
        .arg("--headless=new")
        .arg("--no-sandbox")
        .arg("--disable-gpu")
        .arg("about:blank")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .stdin(std::process::Stdio::null());
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().map_err(|e| format!("Could not start the hand browser ({}): {e}", executable.display()))?;
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(|e| format!("Could not prepare the browser connection: {e}"))?;
    let list_url = format!("http://127.0.0.1:{port}/json/list");
    let mut ws_url: Option<String> = None;
    for _ in 0..80 {
        if let Ok(response) = client.get(&list_url).send().await {
            if let Ok(Value::Array(items)) = response.json::<Value>().await {
                for item in items {
                    let kind = item.get("type").and_then(|v| v.as_str()).unwrap_or("");
                    let url = item.get("url").and_then(|v| v.as_str()).unwrap_or("");
                    if kind == "page" && (url == "about:blank" || url.starts_with("http")) {
                        if let Some(ws) = item.get("webSocketDebuggerUrl").and_then(|v| v.as_str()) {
                            ws_url = Some(ws.to_string());
                            break;
                        }
                    }
                }
            }
        }
        if ws_url.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
    let Some(ws_url) = ws_url else {
        let _ = child.kill().await;
        return Err(format!(
            "The hand browser started but did not open a debug port within 20 seconds. Check that {} runs on this computer.",
            executable.display()
        ));
    };
    let handle = match CdpHandle::connect(&ws_url).await {
        Ok(h) => h,
        Err(error) => {
            let _ = child.kill().await;
            return Err(error);
        }
    };
    let mut session = BrowserSession {
        handle,
        child,
        profile_dir: profile_dir.to_path_buf(),
        executable: executable.to_path_buf(),
        current_url: "about:blank".to_string(),
        title: String::new(),
    };
    let _ = session.handle.call("Page.enable", json!({})).await;
    let _ = session.handle.call("Runtime.enable", json!({})).await;
    session.set_viewport(1280, 820).await;
    let _ = start_url;
    Ok(session)
}
