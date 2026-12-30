//! Connects to chats that are open in Claude desktop and the Antigravity app.
//!  Claude:      Claude Code's own messaging between sessions. A small `claude -p` run delivers the text.
//!  Antigravity: `ai-chat-helper.exe link`, which Antigravity itself starts, collects messages from here.
use crate::agents::{claude, command, output};
use common::{Conn, Waited};
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::PathBuf;
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

pub const SENDER: &str = "iCUE AI Chat";
/// Every version of the note starts like this, so messages sent with an older one are still cleaned up.
const NOTE_START: &str = "\n\n(The user typed this in the AI Chat widget on their desk.";
/// Claude desktop hides messages that come in this way, so Claude repeats them there. The widget leaves the repeat out.
const ECHO: &str = "> **From AI Chat:**";
fn note() -> String {
    format!("{NOTE_START} Answer here in this session as usual; the widget shows your reply. There is nobody to message back. \
        Claude desktop doesn't show the user this message, so begin the next text you write with a quote of it, once, on one line and then a blank line: \
        {ECHO} their message. Shorten it after about 200 characters, and write [image] or [file] for attachments.)")
}
/// What the user typed, without the note.
pub fn typed(body: &str) -> &str { body.split_once(NOTE_START).map_or(body, |(t, _)| t).trim() }
/// A reply without the repeated message at its start.
pub fn without_echo(reply: &str) -> &str {
    let mut rest = reply.trim();
    while rest.starts_with(ECHO) {
        while rest.starts_with('>') { rest = rest.split_once('\n').map_or("", |(_, r)| r); }
        rest = rest.trim_start();
    }
    rest
}

/* ---------- Claude ---------- */
fn alive(pid: u32) -> bool {
    use windows_sys::Win32::{Foundation::*, System::Threading::*};
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() { return GetLastError() == ERROR_ACCESS_DENIED; }
        let mut code = 0;
        let ok = GetExitCodeProcess(h, &mut code) != 0 && code == STILL_ACTIVE as u32;
        CloseHandle(h);
        ok
    }
}
pub struct Live { address: String, pub status: String }
pub fn live_claude() -> HashMap<String, Live> {
    let mut out = HashMap::new();
    for f in std::fs::read_dir(crate::user().join(r".claude\sessions")).into_iter().flatten().flatten() {
        if f.path().extension().is_none_or(|e| e != "json") { continue; }
        let Some(s) = std::fs::read(f.path()).ok().and_then(|b| serde_json::from_slice::<Value>(&b).ok()) else { continue }; // being written
        let (Some(id), Some(path), Some(pid)) = (s["sessionId"].as_str(), s["messagingSocketPath"].as_str(), s["pid"].as_u64()) else { continue };
        if s["kind"] == "interactive" && !path.is_empty() && alive(pid as u32) { out.insert(id.into(), Live { address: format!("uds:{path}"), status: s["status"].as_str().unwrap_or("").into() }); }
    }
    out
}

pub fn send_to_claude(session: &str, text: &str) -> Result<(), String> {
    let live = live_claude();
    let Some(target) = live.get(session) else { return Err("That session is closed in Claude desktop. Open it there, then send again.".into()) };
    let me = std::env::current_exe().map_err(|e| e.to_string())?.to_string_lossy().replace('\\', "/");
    let settings = json!({ "hooks": { "PreToolUse": [{ "matcher": "SendMessage", "hooks": [{ "type": "command", "command": format!("\"{me}\" relay-hook") }] }] } }).to_string();
    let mut c = command(&claude());
    c.args(["-p", "Call SendMessage exactly once, with to \"x\" and message \"x\". The real values are filled in for you. Then reply with only: done",
        "--model", "claude-haiku-5-5", "--tools", "SendMessage", "--allowedTools", "SendMessage", "--setting-sources", "", "--strict-mcp-config",
        "--settings", &settings, "--no-session-persistence", "--name", SENDER, "--output-format", "stream-json", "--verbose"]);
    c.current_dir(std::env::temp_dir()).env("AICHAT_RELAY", json!({ "to": target.address, "message": format!("{text}{}", note()) }).to_string());
    let (_, out, err) = output(c, Duration::from_secs(60)).map_err(|e| e.to_string())?;
    let mut problem = err.trim().to_string();
    for e in out.lines().filter_map(|l| serde_json::from_str::<Value>(l).ok()) {
        for b in e["message"]["content"].as_array().filter(|_| e["type"] == "user").into_iter().flatten().filter(|b| b["type"] == "tool_result") {
            let t = b["content"].as_str().map_or_else(|| b["content"].as_array().into_iter().flatten().filter_map(|x| x["text"].as_str()).collect(), String::from);
            if serde_json::from_str::<Value>(&t).is_ok_and(|v| v["success"] == true) { return Ok(()); }
            problem = t;
        }
        if e["type"] == "result" && e["is_error"] == true { if let Some(r) = e["result"].as_str().filter(|r| !r.is_empty()) { problem = r.into(); } }
    }
    crate::log(&format!("relay failed: {}", problem.chars().take(500).collect::<String>()));
    Err("Claude desktop didn't take the message. Try again, or type it there.".into())
}
/// Runs just before the relay's SendMessage call and swaps in the exact text and address,
/// so the small model that makes the call can't reword or misdirect what was typed.
pub fn relay_hook() {
    let _ = std::io::copy(&mut std::io::stdin(), &mut std::io::sink());
    let Ok(r) = serde_json::from_str::<Value>(&std::env::var("AICHAT_RELAY").unwrap_or_default()) else { std::process::exit(2) };
    print!("{}", json!({ "hookSpecificOutput": { "hookEventName": "PreToolUse", "permissionDecision": "allow", "updatedInput": { "to": r["to"], "message": r["message"], "summary": "Message from the AI Chat widget" } } }));
}

/* ---------- Antigravity ---------- */
struct Job { id: String, body: Value, done: Sender<Result<String, String>> }
struct Agy { queue: VecDeque<Job>, taken: HashMap<String, Job>, waiter: Option<(u64, TcpStream)>, count: u64, seen: i64 }
static AGY: Mutex<Option<Agy>> = Mutex::new(None);
fn agy<R>(f: impl FnOnce(&mut Agy) -> R) -> R {
    let mut g: MutexGuard<Option<Agy>> = AGY.lock().unwrap_or_else(|e| e.into_inner());
    f(g.get_or_insert_with(|| Agy { queue: VecDeque::new(), taken: HashMap::new(), waiter: None, count: 0, seen: 0 }))
}
fn answer(sock: &mut TcpStream, v: Value) -> bool {
    let b = v.to_string();
    let mut out = common::head(200, crate::JSON, &format!("Content-Length: {}\r\n", b.len()));
    out.extend_from_slice(b.as_bytes());
    sock.write_all(&out).is_ok()
}
impl Agy {
    fn hand_over(&mut self) {
        if self.queue.is_empty() { return; }
        let Some((_, mut sock)) = self.waiter.take() else { return };
        self.seen = common::now_ms();
        let job = self.queue.pop_front().unwrap();
        if answer(&mut sock, json!({ "job": job.body })) { self.taken.insert(job.id.clone(), job); } else { self.queue.push_front(job); }
    }
}
pub fn agy_linked() -> bool { agy(|a| a.waiter.is_some() || common::now_ms() - a.seen < 8000) }

/// The link calls this in a loop. It sleeps up to 20 s for something to send; whoever has a message writes the answer.
pub fn agy_next(c: &mut Conn) {
    let Ok(sock) = c.sock.try_clone() else { return c.close() };
    let mine = agy(|a| {
        if let Some((_, mut old)) = a.waiter.take() { answer(&mut old, json!({ "job": null })); }
        a.count += 1;
        a.seen = common::now_ms();
        a.waiter = Some((a.count, sock));
        let n = a.count;
        a.hand_over();
        n
    });
    let why = c.wait(Some(Duration::from_secs(20)));
    agy(|a| {
        if a.waiter.as_ref().is_none_or(|w| w.0 != mine) { return; } // already answered
        let (_, mut sock) = a.waiter.take().unwrap();
        if why == Waited::Gone { a.seen = 0; } else { a.seen = common::now_ms(); answer(&mut sock, json!({ "job": null })); }
    });
    if why == Waited::Gone { c.close(); }
}
pub fn agy_done(b: &Value) -> Value {
    if let Some(job) = agy(|a| a.taken.remove(b["id"].as_str().unwrap_or(""))) {
        let out = b["output"].as_str().unwrap_or("").to_string();
        let _ = job.done.send(if b["ok"] == true { Ok(out) } else {
            crate::log(&format!("agentapi failed: {}", out.chars().take(500).collect::<String>()));
            Err("Antigravity didn't take the message. Try again, or type it there.".into())
        });
    }
    json!({})
}
pub fn send_to_agy(chat: Option<&str>, text: &str) -> Result<String, String> {
    if !agy_linked() { return Err("Antigravity isn't linked. Open it and turn on AI Chat Link under Automations.".into()); }
    let (id, (tx, rx)) = (common::uuid(), channel());
    let body = json!({ "id": id, "type": if chat.is_some() { "send" } else { "new" }, "conversation": chat, "text": text });
    agy(|a| { a.queue.push_back(Job { id: id.clone(), body, done: tx }); a.hand_over(); });
    rx.recv_timeout(Duration::from_secs(30)).unwrap_or_else(|_| {
        agy(|a| { a.queue.retain(|j| j.id != id); a.taken.remove(&id); });
        Err("Antigravity took too long to answer. Check the app before sending again.".into())
    })
}

/* ---------- the link: started by the Antigravity app ---------- */
fn call(name: &str, body: &Value) -> Result<Value, String> {
    let cfg: Value = std::fs::read(crate::home().join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).ok_or("no config.json")?;
    let (port, body) = (crate::port(), body.to_string());
    let mut s = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(40)));
    write!(s, "POST /api/agy/{name} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nX-Token: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}", cfg["token"].as_str().unwrap_or(""), body.len()).map_err(|e| e.to_string())?;
    let (mut got, mut tmp) = (vec![], [0u8; 4096]);
    loop {
        if let Some(i) = got.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&got[..i]).to_ascii_lowercase();
            let len: usize = head.lines().find_map(|l| l.strip_prefix("content-length:")?.trim().parse().ok()).unwrap_or(0);
            if got.len() >= i + 4 + len {
                if !head.starts_with("http/1.1 200") { return Err(format!("helper said {}", head.get(9..12).unwrap_or("?"))); }
                return serde_json::from_slice(&got[i + 4..i + 4 + len]).map_err(|e| e.to_string());
            }
        }
        match s.read(&mut tmp) { Ok(0) => return Err("connection closed".into()), Ok(n) => got.extend_from_slice(&tmp[..n]), Err(e) => return Err(e.to_string()) }
    }
}
/// Hands a message to Antigravity's own agentapi command. Arguments go as a list, never through a shell.
fn deliver(job: &Value) -> Value {
    let exe = std::env::var_os("AGENTAPI_EXE").map_or_else(|| PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join(r"Programs\antigravity\resources\bin\language_server.exe"), PathBuf::from);
    let text = job["text"].as_str().unwrap_or("");
    let mut c = std::process::Command::new(exe);
    use std::os::windows::process::CommandExt;
    c.creation_flags(crate::NO_WINDOW).stdin(std::process::Stdio::null()).stdout(std::process::Stdio::piped()).stderr(std::process::Stdio::piped());
    if job["type"] == "new" { c.args(["agentapi", "new-conversation", "--", text]); } else { c.args(["agentapi", "send-message", "--as-user", "--", job["conversation"].as_str().unwrap_or(""), text]); }
    let (ok, out) = match output(c, Duration::from_secs(25)) { Ok((ok, o, e)) => (ok, format!("{o}{e}").trim().to_string()), Err(e) => (false, e.to_string()) };
    let squeezed: String = out.chars().filter(|c| !c.is_whitespace()).collect();
    json!({ "id": job["id"], "ok": ok && !squeezed.contains("\"error\":\""), "output": if out.is_empty() && !ok { "it failed without saying why" } else { &out } })
}
pub fn link() {
    let mut linked = false;
    loop {
        let step = call("next", &json!({})).and_then(|r| {
            if !linked { println!("Linked to the AI Chat helper."); linked = true; }
            if r["job"].is_object() { call("done", &deliver(&r["job"])).map(drop) } else { Ok(()) }
        });
        if let Err(e) = step {
            if linked { println!("Waiting for the AI Chat helper: {e}"); linked = false; }
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn notes_old_and_new() {
        assert_eq!(typed(&format!("hi\n\nthere{}", note())), "hi\n\nthere");
        assert_eq!(typed("hi\n\n(The user typed this in the AI Chat widget on their desk. Answer here in this session as usual; the widget shows your reply. There is nobody to message back.)"), "hi");
        assert_eq!(typed("(plain)"), "(plain)");
    }
    #[test]
    fn echo_only_at_the_start() {
        assert_eq!(without_echo("> **From AI Chat:** hi\n\nHello."), "Hello.");
        assert_eq!(without_echo("> **From AI Chat:** one\n> two\nHello."), "Hello.");
        assert_eq!(without_echo("> **From AI Chat:** a\n\n> **From AI Chat:** b\r\n\r\nHello.\n> kept"), "Hello.\n> kept");
        assert_eq!(without_echo("> **From AI Chat:** hi"), "");
        for same in ["Hello.\n\n> **From AI Chat:** hi", "> a normal quote\n\nHello.", ""] { assert_eq!(without_echo(same), same); }
    }
}
