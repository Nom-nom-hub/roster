//! The real browser driver for a hand: a hidden, offscreen WebView2 window
//! (the one Windows already has for Tauri) that Rust navigates and controls.
//! No paid API, no hosted browser and no extra browser engine.
//!
//! The driver only opens http and https pages on the allowlist, blocks local
//! files and paths, and stops at once when the run's Discard flag is set.

use roster_core::playbooks::BrowserDriver;

pub const PLATFORM_REASON: &str =
    "The embedded web view needs Windows with the WebView2 runtime. Browser steps are off on this system.";

pub struct WebviewDriver {
    #[allow(dead_code)]
    app: tauri::AppHandle,
    #[cfg_attr(not(windows), allow(dead_code))]
    allowed: Vec<String>,
    #[cfg_attr(not(windows), allow(dead_code))]
    cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
}

impl WebviewDriver {
    pub fn new(
        app: tauri::AppHandle,
        allowed: Vec<String>,
        cancel: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Self {
        Self {
            app,
            allowed,
            cancel,
        }
    }
}

/// Try to start the hidden web view once at app open and report, in plain
/// words, why it is off when it cannot start.
pub fn probe(app: &tauri::AppHandle) -> Result<(), String> {
    #[cfg(windows)]
    {
        win::probe(app)
    }
    #[cfg(not(windows))]
    {
        let _ = app;
        Err(PLATFORM_REASON.to_string())
    }
}

#[cfg(not(windows))]
impl BrowserDriver for WebviewDriver {
    fn open(&mut self, _url: &str) -> Result<String, String> {
        Err(PLATFORM_REASON.to_string())
    }
    fn open_local(&mut self, _path: &std::path::Path) -> Result<String, String> {
        Err(PLATFORM_REASON.to_string())
    }
    fn page_text(&mut self) -> Result<String, String> {
        Err(PLATFORM_REASON.to_string())
    }
    fn fill(&mut self, _field: &str, _value: &str) -> Result<(), String> {
        Err(PLATFORM_REASON.to_string())
    }
    fn click(&mut self, _label: &str) -> Result<(), String> {
        Err(PLATFORM_REASON.to_string())
    }
    fn wait_for(&mut self, _condition: &str, _timeout_ms: u64) -> Result<(), String> {
        Err(PLATFORM_REASON.to_string())
    }
    fn read_number(&mut self, _what: &str) -> Result<String, String> {
        Err(PLATFORM_REASON.to_string())
    }
    fn stop(&mut self) {}
    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        Err(PLATFORM_REASON.to_string())
    }
}

#[cfg(windows)]
mod win {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use webview2_com::ExecuteScriptCompletedHandler;
    use windows::core::HSTRING;

    const WINDOW_LABEL: &str = "hand-view";
    const NAV_TIMEOUT: Duration = Duration::from_secs(25);
    const CALL_TIMEOUT: Duration = Duration::from_secs(15);

    fn ensure_window(app: &AppHandle) -> Result<WebviewWindow, String> {
        if let Some(existing) = app.get_webview_window(WINDOW_LABEL) {
            return Ok(existing);
        }
        let (tx, rx) = mpsc::channel::<Result<WebviewWindow, String>>();
        let handle = app.clone();
        app.run_on_main_thread(move || {
            let built = WebviewWindowBuilder::new(
                &handle,
                WINDOW_LABEL,
                WebviewUrl::External("about:blank".parse().expect("about:blank URL")),
            )
            .title("Roster hand view")
            .inner_size(1100.0, 800.0)
            .visible(false)
            .build()
            .map_err(|e| format!("The embedded web view could not start: {e}"));
            let _ = tx.send(built);
        })
        .map_err(|e| format!("The embedded web view could not start: {e}"))?;
        rx.recv_timeout(Duration::from_secs(30))
            .map_err(|_| "The embedded web view did not start in time.".to_string())?
    }

    /// Run a script in the hidden page and return its JSON answer.
    fn eval(app: &AppHandle, script: &str, timeout: Duration) -> Result<String, String> {
        let win = ensure_window(app)?;
        let (tx, rx) = mpsc::channel::<Result<String, String>>();
        let script = script.to_string();
        win.with_webview(move |platform| {
            let outcome: Result<(), String> = (|| {
                let controller = platform.controller();
                let webview = unsafe { controller.CoreWebView2() }
                    .map_err(|e| format!("The embedded web view is not ready: {e}"))?;
                let script = HSTRING::from(script.as_str());
                let sender = tx.clone();
                unsafe {
                    webview
                        .ExecuteScript(
                            &script,
                            &ExecuteScriptCompletedHandler::create(Box::new(move |_error, result| {
                                let _ = sender.send(Ok(result));
                                Ok(())
                            })),
                        )
                        .map_err(|e| format!("The page script could not run: {e}"))?;
                }
                Ok(())
            })();
            if let Err(err) = outcome {
                let _ = tx.send(Err(err));
            }
        })
        .map_err(|e| format!("The embedded web view did not answer: {e}"))?;
        rx.recv_timeout(timeout)
            .map_err(|_| "The page did not answer in time.".to_string())?
    }

    #[derive(serde::Deserialize, Default)]
    struct Reply {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        error: String,
        #[serde(default)]
        text: String,
        #[serde(default)]
        number: String,
        #[serde(default)]
        href: String,
        #[serde(default)]
        ready: String,
        #[serde(default)]
        found: bool,
    }

    /// Shared helpers for the page scripts. Every result is a JSON string with
    /// an `ok` flag, so a step is only reported as worked when it really did.
    const HELPERS: &str = r#"
function _txt(el){ return (el && (el.innerText || el.textContent || '')).replace(/\s+/g,' ').trim(); }
function _attr(el, name){ try { return el.getAttribute(name) || ''; } catch(e){ return ''; } }
function _same(a,b){ return String(a||'').replace(/\s+/g,' ').trim().toLowerCase() === String(b||'').replace(/\s+/g,' ').trim().toLowerCase(); }
function _fields(){ return Array.prototype.slice.call(document.querySelectorAll('input, textarea, select, [contenteditable="true"]')); }
function _labels(el){
  var out=[];
  if(el.name) out.push(el.name);
  if(el.id) out.push(el.id);
  if(el.placeholder) out.push(el.placeholder);
  if(_attr(el,'aria-label')) out.push(_attr(el,'aria-label'));
  if(el.title) out.push(el.title);
  if(el.id){ try { var l=document.querySelector('label[for="'+el.id.replace(/"/g,'\\"')+'"]'); if(l) out.push(_txt(l)); } catch(e){} }
  var p=el.closest('label'); if(p) out.push(_txt(p));
  return out;
}
function _fill(label, value){
  var list=_fields(); var exact=null, partial=null;
  for(var i=0;i<list.length;i++){
    var ls=_labels(list[i]);
    for(var j=0;j<ls.length;j++){
      if(_same(ls[j], label)){ exact=list[i]; break; }
      if(!partial && String(ls[j]).toLowerCase().indexOf(String(label).toLowerCase())>=0) partial=list[i];
    }
    if(exact) break;
  }
  var el=exact||partial;
  if(!el) return {ok:false, error:'The field "'+label+'" was not found on the page.'};
  try { el.focus(); } catch(e){}
  try {
    if(el.isContentEditable){ el.textContent=value; }
    else {
      var proto = el.tagName==='TEXTAREA' ? window.HTMLTextAreaElement.prototype : (el.tagName==='SELECT' ? window.HTMLSelectElement.prototype : window.HTMLInputElement.prototype);
      var desc = Object.getOwnPropertyDescriptor(proto,'value');
      if(desc && desc.set) desc.set.call(el,value); else el.value=value;
    }
    el.dispatchEvent(new Event('input',{bubbles:true}));
    el.dispatchEvent(new Event('change',{bubbles:true}));
  } catch(e){ return {ok:false, error:'The field "'+label+'" could not be filled: '+String(e)}; }
  return {ok:true};
}
function _clickables(){ return Array.prototype.slice.call(document.querySelectorAll('button, [role="button"], input[type="submit"], input[type="button"], a[href]')); }
function _clickNames(el){ return [_txt(el), _attr(el,'aria-label'), _attr(el,'title'), el.value||'', el.id||''].filter(function(s){ return String(s).trim().length>0; }); }
function _click(label){
  var list=_clickables(); var exact=null, partial=null;
  for(var i=0;i<list.length;i++){
    var names=_clickNames(list[i]);
    for(var j=0;j<names.length;j++){
      if(_same(names[j], label)){ exact=list[i]; break; }
      if(!partial && String(names[j]).toLowerCase().indexOf(String(label).toLowerCase())>=0) partial=list[i];
    }
    if(exact) break;
  }
  var el=exact||partial;
  if(!el) return {ok:false, error:'The button "'+label+'" was not found on the page.'};
  if(el.disabled) return {ok:false, error:'The button "'+label+'" is disabled on the page.'};
  try { el.scrollIntoView({block:'center'}); } catch(e){}
  try { el.click(); } catch(e){ return {ok:false, error:'The button "'+label+'" could not be clicked: '+String(e)}; }
  return {ok:true};
}
function _readNumber(what){
  var want=String(what||'').trim();
  var re=/-?\d[\d,]*(?:\.\d+)?/;
  var fields=_fields();
  for(var k=0;k<fields.length;k++){
    var ls=_labels(fields[k]);
    for(var m=0;m<ls.length;m++){
      if(_same(ls[m], want)){ var vm=String(fields[k].value||'').match(re); if(vm) return {ok:true, number:vm[0]}; }
    }
  }
  var els=Array.prototype.slice.call(document.querySelectorAll('[data-read], [aria-label], [title], label, th, dt, td, li, p, span, div, h1, h2, h3'));
  for(var i=0;i<els.length;i++){
    var el=els[i];
    var label=_attr(el,'data-read') || _attr(el,'aria-label') || _attr(el,'title') || el.id || '';
    if(_same(label, want)){
      var tm=_txt(el).match(re); if(tm) return {ok:true, number:tm[0]};
    }
  }
  var all=_txt(document.body);
  if(all){
    var at=all.toLowerCase().indexOf(want.toLowerCase());
    if(at>=0){ var after=all.slice(at+want.length, at+want.length+60); var am=after.match(re); if(am) return {ok:true, number:am[0]}; }
  }
  return {ok:false, error:'No number was found for "'+want+'" on the page.'};
}
function _contains(condition){
  var want=String(condition||'').trim();
  if(!want) return false;
  var text=_txt(document.body) || _txt(document.documentElement);
  if(text.toLowerCase().indexOf(want.toLowerCase())>=0) return true;
  if(/^[#.\[a-zA-Z]/.test(want) && !/\s/.test(want)){
    try { if(document.querySelector(want)) return true; } catch(e){}
  }
  return false;
}
"#;

    fn run_js(app: &AppHandle, body: &str) -> Result<Reply, String> {
        let script = format!(
            "(function(){{ {} try {{ {} }} catch(e) {{ return JSON.stringify({{ok:false, error:String((e && e.message) || e)}}); }} }})()",
            HELPERS, body
        );
        let timeout = if body.contains("_contains(") { Duration::from_secs(5) } else { CALL_TIMEOUT };
        let raw = eval(app, &script, timeout)?;
        if raw.trim().is_empty() || raw.trim() == "null" {
            return Err("The page gave no answer.".to_string());
        }
        let inner: String = serde_json::from_str(&raw).unwrap_or(raw);
        let reply: Reply = serde_json::from_str(&inner)
            .map_err(|_| "The page gave an answer the driver could not read.".to_string())?;
        Ok(reply)
    }

    fn js(value: &str) -> String {
        serde_json::to_string(value).unwrap_or_else(|_| "\"\"".to_string())
    }

    fn page_state(app: &AppHandle) -> Result<(String, String), String> {
        let reply = run_js(
            app,
            "return JSON.stringify({ok:true, href:String(location.href), ready:String(document.readyState)});",
        )?;
        Ok((reply.href, reply.ready))
    }

    pub fn probe(app: &AppHandle) -> Result<(), String> {
        let reply = run_js(app, "return JSON.stringify({ok:true, text:String(1+1)});")?;
        if reply.text == "2" {
            Ok(())
        } else {
            Err("The embedded web view answered in an unexpected way.".to_string())
        }
    }

    /// Open a URL in the hidden window and wait for the page it really lands
    /// on. Returns the final address (after redirects).
    pub fn open_url(app: &AppHandle, cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>, url: &str) -> Result<String, String> {
        let parsed: tauri::Url = url
            .parse()
            .map_err(|_| "That is not a full web address. Use one that starts with http:// or https://.".to_string())?;
        let win = ensure_window(app)?;
        let previous = page_state(app).map(|(href, _)| href).unwrap_or_default();
        win.navigate(parsed)
            .map_err(|e| format!("The embedded web view could not open the site: {e}"))?;
        let started = Instant::now();
        loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = stop_loading(app);
                return Err("Stopped.".to_string());
            }
            std::thread::sleep(Duration::from_millis(120));
            if let Ok((href, ready)) = page_state(app) {
                if ready == "complete" && !href.is_empty() && href != "about:blank" {
                    if href != previous {
                        return Ok(href);
                    }
                    // Re-opening the same address: give the reload time to settle.
                    if started.elapsed() > Duration::from_millis(900) {
                        return Ok(href);
                    }
                }
            }
            if started.elapsed() > NAV_TIMEOUT {
                return Err("The page did not finish loading within 25 seconds.".to_string());
            }
        }
    }

    pub fn stop_loading(app: &AppHandle) -> Result<(), String> {
        let win = match app.get_webview_window(WINDOW_LABEL) {
            Some(w) => w,
            None => return Ok(()),
        };
        let _ = win.eval("try { window.stop(); } catch (e) {}");
        Ok(())
    }

    /// Take a small JPEG of the hidden page through the WebView2 DevTools
    /// protocol and return the decoded bytes.
    pub fn screenshot(app: &AppHandle) -> Result<Vec<u8>, String> {
        let win = ensure_window(app)?;
        let (tx, rx) = mpsc::channel::<Result<String, String>>();
        win.with_webview(move |platform| {
            let outcome: Result<(), String> = (|| {
                let controller = platform.controller();
                let webview = unsafe { controller.CoreWebView2() }
                    .map_err(|e| format!("The embedded web view is not ready: {e}"))?;
                let sender = tx.clone();
                unsafe {
                    webview
                        .CallDevToolsProtocolMethod(
                            &HSTRING::from("Page.captureScreenshot"),
                            &HSTRING::from(r#"{"format":"jpeg","quality":60}"#),
                            &CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                                move |_error, result| {
                                    let raw = unsafe { result.to_string() };
                                    let _ = sender.send(Ok(raw));
                                    Ok(())
                                },
                            )),
                        )
                        .map_err(|e| format!("The page could not be captured: {e}"))?;
                }
                Ok(())
            })();
            if let Err(err) = outcome {
                let _ = tx.send(Err(err));
            }
        })
        .map_err(|e| format!("The embedded web view did not answer: {e}"))?;
        let raw = rx
            .recv_timeout(Duration::from_secs(15))
            .map_err(|_| "The page did not answer in time.".to_string())??;
        let parsed: serde_json::Value = serde_json::from_str(&raw)
            .map_err(|_| "The page gave a screenshot answer the driver could not read.".to_string())?;
        let data = parsed
            .get("data")
            .and_then(|v| v.as_str())
            .ok_or_else(|| "The page did not return a screenshot.".to_string())?;
        roster_core::machines::base64_decode(data)
    }

    pub fn page_text(app: &AppHandle) -> Result<String, String> {
        let reply = run_js(
            app,
            "var t=_txt(document.body) || _txt(document.documentElement) || ''; return JSON.stringify({ok:true, text:t});",
        )?;
        if !reply.ok {
            return Err(if reply.error.is_empty() { "The page has no readable text.".to_string() } else { reply.error });
        }
        if reply.text.trim().is_empty() {
            return Err("The page has no readable text.".to_string());
        }
        Ok(reply.text)
    }

    pub fn fill(app: &AppHandle, field: &str, value: &str) -> Result<(), String> {
        let reply = run_js(
            app,
            &format!("return JSON.stringify(_fill({}, {}));", js(field), js(value)),
        )?;
        if reply.ok {
            Ok(())
        } else {
            Err(reply.error)
        }
    }

    pub fn click(app: &AppHandle, label: &str) -> Result<(), String> {
        let reply = run_js(app, &format!("return JSON.stringify(_click({}));", js(label)))?;
        if reply.ok {
            Ok(())
        } else {
            Err(reply.error)
        }
    }

    pub fn read_number(app: &AppHandle, what: &str) -> Result<String, String> {
        let reply = run_js(
            app,
            &format!("return JSON.stringify(_readNumber({}));", js(what)),
        )?;
        if reply.ok {
            if reply.number.is_empty() {
                Err(format!("No number was found for \"{what}\" on the page."))
            } else {
                Ok(reply.number)
            }
        } else {
            Err(reply.error)
        }
    }

    /// Poll the page until the condition shows, the wait runs out or the run is
    /// told to stop.
    pub fn wait_for(
        app: &AppHandle,
        cancel: &std::sync::Arc<std::sync::atomic::AtomicBool>,
        condition: &str,
        timeout_ms: u64,
    ) -> Result<(), String> {
        let started = Instant::now();
        let limit = Duration::from_millis(timeout_ms.clamp(100, 60_000));
        loop {
            if cancel.load(Ordering::SeqCst) {
                let _ = stop_loading(app);
                return Err("Stopped.".to_string());
            }
            let reply = run_js(
                app,
                &format!("return JSON.stringify({{ok:true, found:_contains({})}});", js(condition)),
            )?;
            if reply.found {
                return Ok(());
            }
            if started.elapsed() >= limit {
                let secs = (limit.as_millis() as f64 / 1000.0).round() as i64;
                return Err(format!(
                    "The page did not show \"{condition}\" within {secs} seconds."
                ));
            }
            std::thread::sleep(Duration::from_millis(250));
        }
    }
}

#[cfg(windows)]
impl BrowserDriver for WebviewDriver {
    fn open(&mut self, url: &str) -> Result<String, String> {
        // Safety gate: http/https only, allowlisted host, no local paths.
        let clean = roster_core::playbooks::check_navigation_url(url, &self.allowed)?;
        let final_url = win::open_url(&self.app, &self.cancel, &clean)?;
        // The page may have redirected to another host: check where it landed.
        roster_core::playbooks::check_navigation_url(&final_url, &self.allowed)
            .map_err(|e| format!("The page went somewhere not allowed: {e}"))
    }

    fn open_local(&mut self, path: &std::path::Path) -> Result<String, String> {
        // The caller checked the canonical path stays inside the hand folder.
        let clean = path
            .canonicalize()
            .map_err(|e| format!("Could not open the local page: {e}"))?;
        let url = tauri::Url::from_file_path(&clean)
            .map_err(|_| "Could not turn the local page path into a file URL.".to_string())?;
        win::open_url(&self.app, &self.cancel, url.as_str())
    }

    fn page_text(&mut self) -> Result<String, String> {
        win::page_text(&self.app)
    }

    fn fill(&mut self, field: &str, value: &str) -> Result<(), String> {
        win::fill(&self.app, field, value)
    }

    fn click(&mut self, label: &str) -> Result<(), String> {
        win::click(&self.app, label)
    }

    fn wait_for(&mut self, condition: &str, timeout_ms: u64) -> Result<(), String> {
        win::wait_for(&self.app, &self.cancel, condition, timeout_ms)
    }

    fn read_number(&mut self, what: &str) -> Result<String, String> {
        win::read_number(&self.app, what)
    }

    fn stop(&mut self) {
        let _ = win::stop_loading(&self.app);
    }

    fn screenshot(&mut self) -> Result<Vec<u8>, String> {
        win::screenshot(&self.app)
    }
}
