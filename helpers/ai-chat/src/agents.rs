//! Runs one chat turn through the Claude Code or Antigravity CLI, using the logins already on this PC.
use crate::images::{self, Attached};
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Read, Write};
use std::os::windows::io::AsRawHandle;
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::time::Duration;

fn from_env(name: &str, base: &str, rest: &str) -> PathBuf {
    std::env::var_os(name).map_or_else(|| PathBuf::from(std::env::var_os(base).unwrap_or_default()).join(rest), PathBuf::from)
}
pub fn claude() -> PathBuf { from_env("CLAUDE_EXE", "APPDATA", r"npm\node_modules\@anthropic-ai\claude-code\bin\claude.exe") }
pub fn agy() -> PathBuf { from_env("AGY_EXE", "LOCALAPPDATA", r"agy\bin\agy.exe") }
pub fn claude_models() -> Value {
    json!([{ "id": "claude-opus-5-6", "name": "Opus 5.6" }, { "id": "claude-sonnet-5-6", "name": "Sonnet 5.6" }, { "id": "claude-haiku-5-5", "name": "Haiku 5.5" }])
}

const STYLE: &str = "You are chatting through a small touch screen widget on the user's desk, and replies may be read aloud. Be brief and conversational: lead with the answer, use short paragraphs, and avoid tables and long code unless asked. When you ask the user to choose between options, end your reply with a fenced ```choices block containing a JSON array of 2 to 5 short button labels (e.g. [\"Option A\", \"Option B\"]). You cannot change files or run commands from here. If asked to, say so and describe what to do instead.";
const STYLE_PROJECT: &str = " You can list, search and read files in the current project folder with your read tools, so look there before answering questions about the project.";
// Antigravity will write files once a user says "approved", so block every action that changes something.
const AGY_SETTINGS: &str = r#"{"permissions":{"deny":["write_file(*)","command(*)","mcp(*)","execute_url(*)"]}}"#;

/// Starts a program without a window. A parent Claude Code session's variables are not passed on.
pub fn command(exe: &Path) -> Command {
    let mut c = Command::new(exe);
    for (k, _) in std::env::vars_os() {
        let n = k.to_string_lossy();
        if n == "CLAUDECODE" || n.starts_with("CLAUDE_CODE_") || n.starts_with("ANTHROPIC_") { c.env_remove(&k); }
    }
    c.creation_flags(crate::NO_WINDOW).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    c
}
fn not_started(exe: &Path, e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::NotFound { format!("{} was not found on this PC.", exe.file_name().unwrap_or_default().to_string_lossy()) } else { e.to_string() }
}
fn collect(from: Option<impl Read + Send + 'static>) -> std::sync::mpsc::Receiver<String> {
    let (tx, rx) = std::sync::mpsc::channel();
    common::go(move || { let mut b = vec![]; if let Some(mut f) = from { let _ = f.read_to_end(&mut b); } let _ = tx.send(String::from_utf8_lossy(&b).into_owned()); });
    rx
}
fn wait(child: &Child, limit: Duration) -> bool {
    unsafe { windows_sys::Win32::System::Threading::WaitForSingleObject(child.as_raw_handle() as _, limit.as_millis() as u32) == 0 }
}
/// Runs a program to its end, or stops it when the time is over. Gives success, output and errors.
pub fn output(mut c: Command, limit: Duration) -> std::io::Result<(bool, String, String)> {
    let mut child = c.spawn()?;
    let (out, err) = (collect(child.stdout.take()), collect(child.stderr.take()));
    let in_time = wait(&child, limit);
    if !in_time { let _ = child.kill(); }
    let ok = child.wait()?.success() && in_time;
    let get = |rx: std::sync::mpsc::Receiver<String>| rx.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    Ok((ok, get(out), get(err)))
}

/// Lets another request end a running answer.
#[derive(Clone, Default)]
pub struct Stop { pid: Arc<AtomicU32>, stopped: Arc<AtomicBool> }
impl Stop {
    pub fn stop(&self) {
        self.stopped.store(true, SeqCst);
        let pid = self.pid.load(SeqCst);
        if pid != 0 { let _ = Command::new("taskkill").args(["/PID", &pid.to_string(), "/T", "/F"]).creation_flags(crate::NO_WINDOW).output(); }
    }
}

pub struct Ask<'a> { pub app: &'a str, pub prompt: &'a str, pub model: &'a str, pub cwd: &'a Path, pub project: bool, pub native: Option<(String, bool)>, pub images: &'a [Attached], pub folders: &'a [std::path::PathBuf] }
#[derive(Default)]
pub struct Answer { pub id: Option<String>, pub text: Option<String>, pub stopped: bool }
pub enum Part { Text(String), Status(&'static str) }

fn run(exe: &Path, args: &[&str], cwd: &Path, input: &str, stop: &Stop, mut on: impl FnMut(Value)) -> Result<(i32, String), String> {
    let mut child = command(exe).args(args).current_dir(cwd).stdin(Stdio::piped()).spawn().map_err(|e| not_started(exe, e))?;
    stop.pid.store(child.id(), SeqCst);
    if stop.stopped.load(SeqCst) { stop.stop(); }
    let (mut stdin, input) = (child.stdin.take().unwrap(), input.to_string());
    common::go(move || { let _ = stdin.write_all(input.as_bytes()); });
    let err = collect(child.stderr.take());
    let mut lines = BufReader::new(child.stdout.take().unwrap());
    let mut line = vec![];
    while { line.clear(); lines.read_until(b'\n', &mut line).is_ok_and(|n| n > 0) } { if let Ok(e) = serde_json::from_slice(&line) { on(e); } }
    let code = child.wait().map_err(|e| e.to_string())?.code().unwrap_or(1);
    stop.pid.store(0, SeqCst);
    let err = err.recv_timeout(Duration::from_secs(2)).unwrap_or_default();
    let from = err.char_indices().rev().nth(1999).map_or(0, |(i, _)| i);
    Ok((code, err[from..].trim().to_string()))
}

pub fn ask(a: &Ask, stop: &Stop, mut on: impl FnMut(Part)) -> Result<Answer, String> {
    let (mut id, mut result, mut error) = (None, None::<String>, None::<String>);
    let style = if a.project { format!("{STYLE}{STYLE_PROJECT}") } else { STYLE.to_string() };
    let text = |v: &Value| v.as_str().map(String::from);
    let folders: Vec<String> = a.folders.iter().map(|f| f.to_string_lossy().into_owned()).collect(); // files the user attached
    let (end, who) = if a.app == "claude" {
        let mut args = vec!["-p", "--model", a.model, "--output-format", "stream-json", "--include-partial-messages", "--verbose", "--strict-mcp-config", "--setting-sources", "",
            "--append-system-prompt", &style, "--tools", if a.project { "Read,Grep,Glob" } else if a.folders.is_empty() { "" } else { "Read" }];
        for f in &folders { args.extend(["--add-dir", f]); }
        if let Some((id, fork)) = &a.native {
            args.extend(["--resume", id]);
            if *fork { args.push("--fork-session"); } // reply in a copy, never inside a session another window has open
        }
        let stream_in = if a.images.is_empty() {
            None
        } else {
            args.extend(["--input-format", "stream-json"]);
            let mut blocks: Vec<Value> = vec![];
            for img in a.images {
                if let Ok(bytes) = std::fs::read(&img.path) {
                    blocks.push(json!({
                        "type": "image",
                        "source": {
                            "type": "base64",
                            "media_type": img.media_type,
                            "data": common::base64(&bytes, false),
                        }
                    }));
                }
            }
            blocks.push(json!({ "type": "text", "text": a.prompt }));
            Some(format!("{}\n", json!({ "type": "user", "message": { "role": "user", "content": blocks } })))
        };
        let mut wrote = false;
        (run(&claude(), &args, a.cwd, stream_in.as_deref().unwrap_or(a.prompt), stop, |e| {
            if e["parent_tool_use_id"].as_str().is_some_and(|p| !p.is_empty()) { return; }
            let ev = &e["event"];
            if e["type"] == "stream_event" {
                match (ev["type"].as_str(), ev["content_block"]["type"].as_str()) {
                    (Some("content_block_start"), Some("text")) if wrote => on(Part::Text("\n\n".into())),
                    (Some("content_block_start"), Some("thinking")) => on(Part::Status("Thinking")),
                    (Some("content_block_start"), Some("tool_use")) => on(Part::Status(if ev["content_block"]["name"] == "Read" { "Reading files" } else { "Searching files" })),
                    (Some("content_block_delta"), _) if ev["delta"]["type"] == "text_delta" => { wrote = true; on(Part::Text(text(&ev["delta"]["text"]).unwrap_or_default())); }
                    _ => {}
                }
            } else if e["type"] == "result" {
                id = text(&e["session_id"]);
                if e["is_error"] == true {
                    let list = e["errors"].as_array().map(|l| l.iter().filter_map(Value::as_str).collect::<Vec<_>>().join(" "));
                    error = [text(&e["result"]), list, Some("Claude could not answer.".into())].into_iter().flatten().find(|t| !t.is_empty());
                } else { result = text(&e["result"]); }
            }
        }), "Claude")
    } else {
        let extra = if a.project { " Those tools are list_dir, find_by_name, grep_search and view_file, and they do work here." } else { "" };
        let img_dir = images::dir().to_string_lossy().into_owned();
        let user_part = if a.images.is_empty() {
            a.prompt.to_string()
        } else {
            let list = a.images.iter().map(|i| format!("- {}", i.path.display())).collect::<Vec<_>>().join("\n");
            format!("The user attached image(s). Inspect them with view_file before answering:\n{list}\n\n{}", a.prompt)
        };
        let full = if a.native.is_some() { user_part } else { format!("<instructions>\n{style}{extra}\n</instructions>\n\n{user_part}") };
        let mut args = vec!["-p", &full, "--model", a.model, "--settings", AGY_SETTINGS, "--sandbox", "--disable-slash-commands", "--output-format", "stream-json", "--print-timeout", "10m"];
        if !a.images.is_empty() || a.prompt.contains("[Attached image:") { args.extend(["--add-dir", &img_dir]); }
        for f in &folders { args.extend(["--add-dir", f]); }
        if let Some((id, _)) = &a.native { args.extend(["--conversation", id]); }
        let mut step = Value::Null;
        (run(&agy(), &args, a.cwd, "", stop, |e| {
            let s = &e["step_update"];
            match e["event"].as_str() {
                Some("init") => id = text(&e["conversation_id"]),
                Some("step_update") => {
                    let delta = s["text_delta"].as_str().filter(|d| !d.is_empty() && s["step_type"] == "agent_response");
                    if let Some(d) = delta {
                        if !step.is_null() && step != s["step_index"] { on(Part::Text("\n\n".into())); }
                        step = s["step_index"].clone();
                        on(Part::Text(d.into()));
                    } else if s["state"] == "ACTIVE" && s["step_type"] != "user_input" { on(Part::Status("Working")); }
                }
                Some("result") => {
                    let r = &e["result"];
                    result = text(&r["response"]).map(|t| t.trim().to_string());
                    if r["status"] != "SUCCESS" {
                        error = [&r["error"], &r["message"]].into_iter().find(|v| !v.is_null() && *v != "").map(|v| text(v).unwrap_or_else(|| v.to_string()))
                            .or(Some(format!("Antigravity stopped: {}", r["status"].as_str().unwrap_or("undefined"))));
                    }
                }
                _ => {}
            }
        }), "Antigravity")
    };
    let end = end;
    if stop.stopped.load(SeqCst) { return Ok(Answer { stopped: true, ..Default::default() }); }
    let (code, err) = end?;
    if let Some(e) = error { return Err(e); }
    if code != 0 { return Err(if err.is_empty() { format!("{who} stopped unexpectedly.") } else { err }); }
    Ok(Answer { id, text: result, stopped: false })
}

static AGY_MODELS: Mutex<Option<Value>> = Mutex::new(None);
pub fn agy_models() -> Value {
    let mut known = AGY_MODELS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(m) = &*known { return m.clone(); }
    let mut c = command(&agy());
    c.arg("models");
    let out = output(c, Duration::from_secs(45)).map(|o| o.1).unwrap_or_default();
    let list: Vec<Value> = out.lines().filter_map(|l| {
        let p: Vec<&str> = l.split('\t').collect();
        (p.len() == 2 && crate::is_model(p[0])).then(|| json!({ "id": p[0], "name": p[1].trim() }))
    }).collect();
    let list = Value::from(list);
    if list != json!([]) { *known = Some(list.clone()); } // otherwise try again next time
    list
}
