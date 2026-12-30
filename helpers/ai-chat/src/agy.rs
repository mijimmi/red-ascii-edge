//! Reads the Antigravity app's chats (read only): the list from its summary database, through the SQLite that ships
//! with Windows, and the text from each chat's transcript.
use crate::sessions::{is_id, Tail};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::{HashMap, VecDeque};
use std::ffi::{c_char, c_int, c_void, CStr, CString};
use std::path::{Path, PathBuf};
use std::ptr::null_mut;
use std::sync::Mutex;
use std::time::SystemTime;

#[link(name = "winsqlite3", kind = "raw-dylib")]
extern "C" {
    fn sqlite3_open_v2(file: *const c_char, db: *mut *mut c_void, flags: c_int, vfs: *const c_char) -> c_int;
    fn sqlite3_busy_timeout(db: *mut c_void, ms: c_int) -> c_int;
    fn sqlite3_prepare_v2(db: *mut c_void, sql: *const c_char, n: c_int, st: *mut *mut c_void, tail: *mut *const c_char) -> c_int;
    fn sqlite3_step(st: *mut c_void) -> c_int;
    fn sqlite3_column_text(st: *mut c_void, i: c_int) -> *const c_char;
    fn sqlite3_finalize(st: *mut c_void) -> c_int;
    fn sqlite3_close(db: *mut c_void) -> c_int;
}

#[derive(Clone)]
struct Row { id: String, title: String, modified: String, folders: String, status: String }
pub struct Chat { pub project: String, pub title: String, pub working: bool, pub messages: Vec<Value> }

fn root() -> PathBuf { crate::user().join(r".gemini\antigravity") }

type Stamp = [Option<(SystemTime, u64)>; 2];
static ROWS: Mutex<Option<(Stamp, Vec<Row>)>> = Mutex::new(None);
/// The database is only opened again after Antigravity has written to it.
fn rows() -> Vec<Row> {
    let db = root().join("conversation_summaries.db");
    let stamp = [db.clone(), root().join("conversation_summaries.db-wal")].map(|f| std::fs::metadata(f).ok().and_then(|m| Some((m.modified().ok()?, m.len()))));
    if stamp[0].is_none() { return vec![]; }
    let mut cache = ROWS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((s, r)) = &*cache { if *s == stamp { return r.clone(); } }
    let Some(r) = query(&db) else { return vec![] };
    *cache = Some((stamp, r.clone()));
    r
}
fn query(db: &Path) -> Option<Vec<Row>> {
    const READ_ONLY: c_int = 1;
    const ROW: c_int = 100;
    const DONE: c_int = 101;
    let file = CString::new(db.to_str()?).ok()?;
    let sql = c"select conversation_id, title, last_modified_time, workspace_uris, status from conversation_summaries where coalesce(parent_conversation_id, '') = ''";
    let (mut h, mut st, mut out) = (null_mut(), null_mut(), None);
    unsafe {
        if sqlite3_open_v2(file.as_ptr(), &mut h, READ_ONLY, std::ptr::null()) == 0 {
            sqlite3_busy_timeout(h, 250);
            if sqlite3_prepare_v2(h, sql.as_ptr(), -1, &mut st, null_mut()) == 0 {
                let mut list = vec![];
                let end = loop {
                    let r = sqlite3_step(st);
                    if r != ROW { break r; }
                    let col = |i| { let p = sqlite3_column_text(st, i); if p.is_null() { String::new() } else { CStr::from_ptr(p).to_string_lossy().into_owned() } };
                    let row = Row { id: col(0), title: col(1), modified: col(2), folders: col(3), status: col(4) };
                    if is_id(&row.id) { list.push(row); }
                };
                if end == DONE { out = Some(list); }
                sqlite3_finalize(st);
            }
        }
        sqlite3_close(h);
    }
    out
}

fn folder(r: &Row) -> Option<String> {
    let uri = r.folders.split_once("file:///")?.1.split(['"', ']', ',']).next().filter(|u| !u.is_empty())?;
    Some(crate::unescape(uri).replace('/', "\\"))
}
fn name(cwd: &Option<String>) -> String {
    cwd.as_ref().map_or("No folder".into(), |c| Path::new(c).file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()))
}
fn title(r: &Row) -> &str { if r.title.is_empty() { "Untitled chat" } else { &r.title } }
fn working(r: &Row) -> bool { r.status.contains("RUNNING") }

#[derive(Deserialize)]
struct Step { #[serde(rename = "type")] kind: Option<String>, content: Option<Value>, created_at: Option<String>, step_index: Option<Value>, model: Option<String> }
struct Log { tail: Tail, messages: VecDeque<Value> }
static LOGS: Mutex<Option<HashMap<String, Log>>> = Mutex::new(None);

fn messages<R>(id: &str, look: impl FnOnce(&VecDeque<Value>) -> R) -> R {
    let file = root().join("brain").join(id).join(r".system_generated\logs\transcript.jsonl");
    let mut logs = LOGS.lock().unwrap_or_else(|e| e.into_inner());
    let logs = logs.get_or_insert_default();
    if logs.len() > 40 { logs.clear(); }
    let size = std::fs::metadata(&file).map_or(0, |m| m.len());
    if size == 0 && !logs.contains_key(id) { return look(&VecDeque::new()); }
    let log = logs.entry(id.into()).or_insert(Log { tail: Tail { at: 0 }, messages: VecDeque::new() });
    if size < log.tail.at { *log = Log { tail: Tail { at: 0 }, messages: VecDeque::new() }; } // written anew
    if size > log.tail.at {
        let list = &mut log.messages;
        let _ = log.tail.read(&file, false, |l| {
            let Ok(e) = serde_json::from_slice::<Step>(l) else { return };
            let text = e.content.as_ref().and_then(Value::as_str).unwrap_or("");
            let at = e.created_at.as_deref().and_then(common::parse_iso).unwrap_or(0);
            let key = format!("{id}-{}", e.step_index.map_or("undefined".into(), |v| v.as_str().map_or_else(|| v.to_string(), String::from)));
            match e.kind.as_deref() {
                Some("USER_INPUT") => {
                    let text = text.split_once("<USER_REQUEST>").and_then(|(_, r)| r.split_once("</USER_REQUEST>")).map_or(text, |(t, _)| t).trim();
                    if !text.is_empty() { list.push_back(json!({ "id": key, "role": "user", "text": text, "at": at })); }
                }
                Some("PLANNER_RESPONSE") if !text.trim().is_empty() =>
                    list.push_back(json!({ "id": key, "role": "assistant", "app": "agy", "model": e.model, "name": "Antigravity", "text": text.trim(), "at": at })),
                _ => {}
            }
            while list.len() > 30 { list.pop_front(); }
        });
    }
    look(&log.messages)
}

pub fn list_chats(linked: bool) -> Vec<Value> {
    let mut all: Vec<(i64, Row)> = rows().into_iter().map(|r| (common::parse_iso(&r.modified).unwrap_or(0), r)).collect();
    all.sort_by(|a, b| b.0.cmp(&a.0));
    // Antigravity also lists empty chats, so leave those out before counting to 8.
    all.iter().filter_map(|(at, r)| {
        let reply: String = messages(&r.id, |m| Some(m.iter().rfind(|m| m["role"] == "assistant")?["text"].as_str()?.chars().take(600).collect()))?;
        let (cwd, busy) = (folder(r), working(r));
        Some(json!({ "id": r.id, "app": "agy", "project": name(&cwd), "cwd": cwd, "branch": null, "title": title(r), "working": busy, "at": at, "reply": reply, "state": if busy { "working" } else { "replied" }, "live": linked }))
    }).take(8).collect()
}
pub fn read_chat(id: &str) -> Option<Chat> {
    if !is_id(id) { return None; }
    let mut list: Vec<Value> = messages(id, |m| m.iter().cloned().collect());
    let all = rows();
    let row = all.iter().find(|r| r.id == id);
    // Antigravity keeps the pictures it makes next to the chat.
    let bases = json!([row.and_then(folder), root().join("brain").join(id).to_string_lossy()]);
    for m in &mut list { if m["text"].as_str().is_some_and(|t| t.contains("![")) { m["bases"] = bases.clone(); } }
    match row {
        Some(r) => Some(Chat { project: name(&folder(r)), title: title(r).into(), working: working(r), messages: list }),
        None if list.is_empty() => None,
        None => Some(Chat { project: "No folder".into(), title: "New chat".into(), working: true, messages: list }),
    }
}
