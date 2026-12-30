//! Reads Claude Code's local session files (read only) to show projects, titles and the latest replies.
//! The files can be many MB and grow all the time, so each is read from its end once and after that only its new lines.
use crate::live::{live_claude, typed, without_echo, SENDER};
use serde::Deserialize;
use serde_json::{json, value::RawValue, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::UNIX_EPOCH;

/// Follows a growing file. `feed` gets every complete line once.
pub struct Tail { pub at: u64 }
impl Tail {
    pub fn read(&mut self, file: &Path, fresh: bool, mut feed: impl FnMut(&[u8])) -> std::io::Result<()> { self.read_at(file, fresh, |_, l| feed(l)) }
    /// The same, with the place in the file where each line starts.
    pub fn read_at(&mut self, file: &Path, fresh: bool, mut feed: impl FnMut(u64, &[u8])) -> std::io::Result<()> {
        let mut f = std::fs::File::open(file)?;
        f.seek(SeekFrom::Start(self.at))?;
        let mut skip = fresh && self.at > 0; // started in the middle of a line
        let (mut buf, mut tmp) = (Vec::new(), vec![0u8; 65536]);
        loop {
            let n = f.read(&mut tmp)?;
            if n == 0 { return Ok(()); }
            buf.extend_from_slice(&tmp[..n]);
            if !tmp[..n].contains(&b'\n') { continue; }
            let end = buf.iter().rposition(|b| *b == b'\n').unwrap();
            let mut from = self.at;
            for line in buf[..end].split(|b| *b == b'\n') {
                if !std::mem::take(&mut skip) && !line.is_empty() { feed(from, line); }
                from += line.len() as u64 + 1;
            }
            buf.drain(..=end);
            self.at += end as u64 + 1;
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Line<'a> {
    #[serde(rename = "type")] kind: String,
    custom_title: Option<String>, ai_title: Option<String>, last_prompt: Option<String>,
    is_sidechain: Option<bool>, is_meta: Option<bool>,
    cwd: Option<String>, git_branch: Option<String>, timestamp: Option<String>, uuid: Option<String>,
    origin: Option<Origin>,
    #[serde(borrow)] attachment: Option<Attachment<'a>>,
    #[serde(borrow)] message: Option<Message<'a>>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Origin { kind: Option<String>, name: Option<String>, body: Option<String> }
#[derive(Deserialize, Default)]
#[serde(default)]
struct Attachment<'a> { #[serde(rename = "type")] kind: Option<String>, origin: Option<Origin>, #[serde(borrow)] prompt: Option<&'a RawValue> }
#[derive(Deserialize, Default)]
#[serde(default)]
struct Message<'a> { #[serde(borrow)] content: Option<&'a RawValue>, model: Option<String>, stop_reason: Option<String> }
#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")] kind: Option<String>,
    text: Option<String>,
    name: Option<String>,
    input: Option<Value>,
}

/// The text of a message, which is either a string or a list of blocks.
fn blocks(raw: Option<&RawValue>) -> String {
    let Some(raw) = raw.map(RawValue::get) else { return String::new() };
    if raw.starts_with('"') { return serde_json::from_str(raw).unwrap_or_default(); }
    serde_json::from_str::<Vec<Block>>(raw).unwrap_or_default().into_iter().filter(|b| b.kind.as_deref() == Some("text")).filter_map(|b| b.text).collect::<Vec<_>>().join("\n")
}

/// Extracts structured AskUserQuestion blocks from an assistant message.
fn ask_questions(raw: Option<&RawValue>) -> Vec<Value> {
    let Some(raw) = raw.map(RawValue::get) else { return vec![] };
    if !raw.starts_with('[') { return vec![]; }
    let mut out = vec![];
    for b in serde_json::from_str::<Vec<Block>>(raw).unwrap_or_default() {
        if b.kind.as_deref() != Some("tool_use") || b.name.as_deref() != Some("AskUserQuestion") { continue; }
        let Some(qs) = b.input.as_ref().and_then(|v| v["questions"].as_array()) else { continue };
        for q in qs {
            let question = q["question"].as_str().unwrap_or("").trim();
            let opts: Vec<Value> = q["options"].as_array().into_iter().flatten().filter_map(|o| {
                let label = o["label"].as_str()?.trim();
                if label.is_empty() { return None; }
                let desc = o["description"].as_str().unwrap_or("").trim();
                Some(if desc.is_empty() { json!({ "label": label }) } else { json!({ "label": label, "description": desc }) })
            }).collect();
            if !opts.is_empty() {
                out.push(json!({
                    "question": question,
                    "header": q["header"].as_str().unwrap_or(""),
                    "multi": q["multiSelect"] == true,
                    "options": opts,
                }));
            }
        }
    }
    out
}

/// How many pictures the user put into a message.
fn pictures(raw: Option<&RawValue>) -> usize {
    let Some(raw) = raw.map(RawValue::get).filter(|r| r.starts_with('[')) else { return 0 };
    serde_json::from_str::<Vec<Block>>(raw).unwrap_or_default().iter().filter(|b| b.kind.as_deref() == Some("image")).count()
}

/// The checklist Claude keeps while it works, as the desktop app shows it.
fn update_plan(plan: &mut Option<Value>, input: &Value) {
    let (wait, now, done) = ("pending", "in_progress", "completed");
    if let Some(list) = input["items"].as_array() {
        let items: Vec<Value> = list.iter().take(12).filter_map(|i| {
            let status = i["status"].as_str().filter(|s| [wait, now, done].contains(s)).unwrap_or(wait);
            Some(json!({ "text": i["content"].as_str()?, "status": status }))
        }).collect();
        *plan = (!items.is_empty()).then(|| json!({ "intro": input["intro"].as_str().unwrap_or(""), "items": items }));
        return;
    }
    if let Some(p) = plan.as_mut().and_then(Value::as_object_mut) { p.remove("old"); }
    let Some(items) = plan.as_mut().and_then(|p| p["items"].as_array_mut()) else { return };
    let at = |v: &Value| v.as_u64().and_then(|n| (n as usize).checked_sub(1));
    for n in input["done"].as_array().into_iter().flatten().filter_map(at) { if let Some(i) = items.get_mut(n) { i["status"] = done.into(); } }
    let next = if input["advance"] == true { items.iter().position(|i| i["status"] == wait) } else { at(&input["start"]).filter(|n| *n < items.len()) };
    if let Some(n) = next {
        for i in items.iter_mut().filter(|i| i["status"] == now) { i["status"] = done.into(); }
        items[n]["status"] = now.into();
    }
}
/// A new request came in. A finished checklist goes; an unfinished one stays, marked, until Claude touches it again.
fn age_plan(plan: &mut Option<Value>) {
    if plan.as_ref().is_some_and(|p| p["items"].as_array().is_some_and(|l| l.iter().all(|i| i["status"] == "completed"))) { *plan = None; }
    if let Some(p) = plan { p["old"] = true.into(); }
}
fn keep_plan(plan: &mut Option<Value>, raw: Option<&RawValue>) {
    let Some(raw) = raw.map(RawValue::get).filter(|r| r.contains("mcp__ccd_turn__")) else { return };
    for b in serde_json::from_str::<Vec<Block>>(raw).unwrap_or_default() {
        match (b.kind.as_deref(), b.name.as_deref(), &b.input) {
            (Some("tool_use"), Some("mcp__ccd_turn__update_plan"), Some(input)) => update_plan(plan, input),
            // Wrapping up checks everything off.
            (Some("tool_use"), Some("mcp__ccd_turn__wrap_up"), _) => for i in plan.iter_mut().filter_map(|p| p["items"].as_array_mut()).flatten() { i["status"] = "completed".into(); },
            _ => {}
        }
    }
}

/// Pictures Claude sent as files, with the caption if there is one.
fn sent_pictures(raw: Option<&RawValue>) -> (Vec<Value>, String) {
    let (mut files, mut caption) = (vec![], String::new());
    let Some(raw) = raw.map(RawValue::get).filter(|r| r.contains("SendUserFile")) else { return (files, caption) };
    for b in serde_json::from_str::<Vec<Block>>(raw).unwrap_or_default() {
        let (Some("tool_use"), Some("SendUserFile"), Some(input)) = (b.kind.as_deref(), b.name.as_deref(), &b.input) else { continue };
        let more = crate::shown::sent_files(input);
        if more.is_empty() { continue; }
        files.extend(more);
        if let Some(c) = input["caption"].as_str() { caption = c.trim().to_string(); }
    }
    (files, caption)
}

/// Removes the notes that Claude Code itself puts into prompts.
fn clean(text: &str) -> String {
    let word = |s: &str, more: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || more.contains(c));
    let (mut out, mut rest) = (String::new(), text);
    while let Some(i) = rest.find('<') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let name = &rest[..rest.find(|c: char| !(c.is_ascii_lowercase() || c == '-' || c == '_')).unwrap_or(rest.len())];
        let ours = matches!(name, "system-reminder" | "task-notification" | "cross-session-message")
            || ["local-command-", "command-"].iter().any(|p| name.strip_prefix(p).is_some_and(|n| word(n, "")))
            || name.strip_prefix("ide_").is_some_and(|n| word(n, "_"));
        let after = &rest[name.len()..];
        let body = if !ours { None } else if after.starts_with(' ') { after.split_once('>').map(|(_, b)| b) } else { after.strip_prefix('>') };
        match body.and_then(|b| b.split_once(&format!("</{name}>"))) {
            Some((_, after)) => rest = after,
            None => out.push('<'),
        }
    }
    out.push_str(rest);
    out.trim().to_string()
}

/// What is known about one session. `keep` messages are remembered; the list only needs the latest reply.
struct Info {
    tail: Tail, mtime: i64, size: u64, keep: usize,
    said: i64, // when the last message was written; the file itself also changes when a chat is only opened
    messages: VecDeque<Value>, reply: Option<String>, title: Option<String>, last_prompt: Option<String>, cwd: Option<String>, branch: Option<String>, open: bool, plan: Option<Value>,
}
impl Info {
    /// Reads the last part of a file: the first of `sizes` that holds a reply.
    fn load(file: &Path, sizes: &[u64], keep: usize) -> Info {
        let size = std::fs::metadata(file).map_or(0, |m| m.len());
        let mut last = None;
        for bytes in sizes {
            let mut i = Info { tail: Tail { at: size.saturating_sub(*bytes) }, mtime: 0, size: 0, keep, said: 0, messages: VecDeque::new(), reply: None, title: None, last_prompt: None, cwd: None, branch: None, open: false, plan: None };
            i.grow(file, true);
            let enough = i.reply.is_some() || size <= *bytes;
            last = Some(i);
            if enough { break; }
        }
        last.unwrap()
    }
    fn grow(&mut self, file: &Path, fresh: bool) {
        let mut tail = Tail { at: self.tail.at };
        let _ = tail.read_at(file, fresh, |at, l| self.line(file, at, l));
        self.tail = tail;
    }
    /// Catches up with the file. Costs nothing when it has not changed.
    fn refresh(&mut self, file: &Path, sizes: &[u64]) -> Option<()> {
        let (mtime, size) = stat(file)?;
        if (self.mtime, self.size) != (mtime, size) {
            if size < self.tail.at { *self = Info::load(file, sizes, self.keep); } else { self.grow(file, false); }
            (self.mtime, self.size) = (mtime, size);
        }
        Some(())
    }
    fn add(&mut self, m: Value) {
        self.said = self.said.max(m["at"].as_i64().unwrap_or(0));
        self.messages.push_back(m);
        while self.messages.len() > self.keep { self.messages.pop_front(); }
    }
    fn line(&mut self, file: &Path, place: u64, raw: &[u8]) {
        let Ok(e) = serde_json::from_slice::<Line>(raw) else { return };
        match e.kind.as_str() {
            "custom-title" => self.title = e.custom_title,
            "ai-title" if self.title.is_none() => self.title = e.ai_title,
            "last-prompt" => self.last_prompt = e.last_prompt,
            _ => {}
        }
        if e.is_sidechain == Some(true) { return; }
        let at = e.timestamp.as_deref().and_then(common::parse_iso).unwrap_or(0);
        // Messages from this widget, and ones the user typed while Claude was busy.
        let queued = e.attachment.filter(|a| e.kind == "attachment" && a.kind.as_deref() == Some("queued_command"));
        let waited = queued.is_some();
        let (prompt, from) = queued.map_or((None, None), |a| (a.prompt, a.origin));
        let origin = from.or(e.origin).unwrap_or_default();
        let peer = origin.kind.as_deref() == Some("peer");
        if waited || peer {
            let text = if !peer { clean(&blocks(prompt)) }
                else if origin.name.as_deref() == Some(SENDER) { typed(&origin.body.unwrap_or_default()).to_string() }
                else { String::new() };
            let n = if peer { 0 } else { pictures(prompt) };
            if !text.is_empty() || n > 0 {
                age_plan(&mut self.plan);
                self.add(crate::shown::with_pictures(json!({ "id": e.uuid, "role": "user", "text": text, "at": at }), file, place, n));
            }
            self.open = true;
            return;
        }
        if e.kind != "user" && e.kind != "assistant" { return; }
        if e.cwd.as_ref().is_some_and(|c| !c.is_empty()) { self.cwd = e.cwd; }
        self.branch = e.git_branch.filter(|b| !b.is_empty() && b != "HEAD");
        let m = e.message.unwrap_or_default();
        if e.kind == "user" {
            let text = if e.is_meta == Some(true) { String::new() } else { clean(&blocks(m.content)) };
            let cut = text.starts_with("[Request interrupted");
            self.open = !cut; // a prompt or tool result: Claude still owes an answer
            let n = if e.is_meta == Some(true) { 0 } else { pictures(m.content) };
            if !cut && (!text.is_empty() || n > 0) {
                age_plan(&mut self.plan);
                self.add(crate::shown::with_pictures(json!({ "id": e.uuid, "role": "user", "text": text, "at": at }), file, place, n));
            }
        } else {
            keep_plan(&mut self.plan, m.content);
            let (files, caption) = sent_pictures(m.content);
            let text = Some(without_echo(&blocks(m.content)).to_string()).filter(|t| !t.is_empty()).unwrap_or(caption);
            let questions = ask_questions(m.content);
            if !text.is_empty() || !questions.is_empty() || !files.is_empty() {
                let summary = if !text.is_empty() { text.as_str() } else { questions.first().and_then(|q| q["question"].as_str()).unwrap_or("") };
                if !summary.is_empty() { self.reply = Some(summary.chars().take(600).collect()); }
                let mut msg = json!({ "id": e.uuid, "role": "assistant", "app": "claude", "model": m.model, "name": "Claude", "text": text, "at": at });
                if !questions.is_empty() { msg["questions"] = Value::Array(questions); }
                if !files.is_empty() || msg["text"].as_str().is_some_and(|t| t.contains("![")) { msg["bases"] = json!([self.cwd]); }
                if !files.is_empty() { msg["files"] = files.into(); }
                self.add(msg);
            }
            self.open = m.stop_reason.as_deref() != Some("end_turn");
        }
    }
    fn title(&self) -> String {
        self.title.clone().filter(|t| !t.is_empty()).unwrap_or_else(|| {
            let t: String = clean(self.last_prompt.as_deref().unwrap_or("")).chars().take(80).collect();
            if t.is_empty() { "Untitled session".into() } else { t }
        })
    }
}

fn stat(file: &Path) -> Option<(i64, u64)> {
    let m = std::fs::metadata(file).ok()?;
    Some((m.modified().ok()?.duration_since(UNIX_EPOCH).ok()?.as_millis() as i64, m.len()))
}
pub fn is_id(s: &str) -> bool { s.len() == 36 && s.bytes().all(|b| b == b'-' || b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) }
fn root() -> PathBuf { crate::user().join(r".claude\projects") }

struct Found { id: String, file: PathBuf, mtime: i64 }
/// Newest first. Dates come with the folder listing, so no file is opened for this.
fn files() -> Vec<Found> {
    let mut out = vec![];
    for d in std::fs::read_dir(root()).into_iter().flatten().flatten() {
        if !d.file_type().is_ok_and(|t| t.is_dir()) { continue; }
        for f in std::fs::read_dir(d.path()).into_iter().flatten().flatten() {
            let name = f.file_name();
            let Some(id) = name.to_str().and_then(|n| n.strip_suffix(".jsonl")).filter(|n| is_id(n)) else { continue };
            let Some(t) = f.metadata().ok().and_then(|m| m.modified().ok()?.duration_since(UNIX_EPOCH).ok()) else { continue };
            out.push(Found { id: id.into(), file: f.path(), mtime: t.as_millis() as i64 });
        }
    }
    out.sort_by(|a, b| b.mtime.cmp(&a.mtime));
    out
}

static LIST: Mutex<Option<HashMap<PathBuf, Info>>> = Mutex::new(None);
fn with_info<R>(f: &Found, look: impl FnOnce(&Info) -> R) -> Option<R> {
    const SIZES: [u64; 2] = [300_000, 3_000_000];
    let mut list = LIST.lock().unwrap_or_else(|e| e.into_inner());
    let list = list.get_or_insert_default();
    if list.len() > 200 { list.clear(); }
    let i = list.entry(f.file.clone()).or_insert_with(|| Info::load(&f.file, &SIZES, 0));
    i.refresh(&f.file, &SIZES)?;
    Some(look(i))
}

pub fn project_name(cwd: &str) -> String {
    let dated = |s: &str| s.strip_prefix("scratch-").is_some_and(|d| {
        let b = d.as_bytes();
        b.len() >= 10 && b[4] == b'-' && b[7] == b'-' && [0, 1, 2, 3, 5, 6, 8, 9].iter().all(|i| b[*i].is_ascii_digit())
    });
    if cwd.split(['\\', '/']).skip(1).any(dated) { return "No folder".into(); }
    Path::new(cwd).file_name().map_or(cwd.into(), |n| n.to_string_lossy().into_owned())
}

pub fn list_sessions(hidden: &HashSet<String>, blank: &Path) -> Vec<Value> {
    let (mut out, live) = (vec![], live_claude());
    for f in files().iter().take(60) {
        if hidden.contains(&f.id) { continue; }
        let row = with_info(f, |i| {
            let (reply, cwd) = (i.reply.as_ref()?, i.cwd.as_ref()?);
            if Path::new(cwd) == blank { return None; }
            let on = live.get(&f.id);
            let state = match on {
                Some(l) if l.status == "busy" => "working",
                None if i.open => if common::now_ms() - i.mtime < 120_000 { "working" } else { "paused" },
                _ => "replied",
            };
            Some(json!({ "id": f.id, "app": "claude", "live": on.is_some(), "project": project_name(cwd), "cwd": cwd, "branch": i.branch, "title": i.title(), "reply": reply, "at": if i.said > 0 { i.said } else { i.mtime }, "state": state }))
        });
        out.extend(row.flatten());
    }
    out.sort_by_key(|c: &Value| -c["at"].as_i64().unwrap_or(0));
    out.truncate(20);
    out
}

pub struct Session { pub cwd: String, pub project: String, pub branch: Option<String>, pub title: String, pub messages: Vec<Value>, pub plan: Option<Value> }
static OPEN: Mutex<Option<(String, PathBuf, Info)>> = Mutex::new(None); // the one session being viewed
pub fn read_session(id: &str) -> Option<Session> {
    const SIZES: [u64; 1] = [3_000_000];
    if !is_id(id) { return None; }
    let mut open = OPEN.lock().unwrap_or_else(|e| e.into_inner());
    if open.as_ref().is_none_or(|(i, f, _)| i != id || !f.exists()) {
        let file = std::fs::read_dir(root()).ok()?.flatten().map(|d| d.path().join(format!("{id}.jsonl"))).find(|f| f.is_file())?;
        let i = Info::load(&file, &SIZES, 30);
        *open = Some((id.into(), file, i));
    }
    let (_, file, i) = open.as_mut()?;
    i.refresh(file, &SIZES)?;
    let cwd = i.cwd.clone().filter(|c| Path::new(c).exists())?;
    Some(Session { project: project_name(&cwd), cwd, branch: i.branch.clone(), title: i.title(), messages: i.messages.iter().cloned().collect(), plan: i.plan.clone() })
}

pub fn list_projects() -> Vec<Value> {
    let (mut out, mut seen) = (vec![], HashSet::new());
    for f in files().iter().take(120) {
        let Some((Some(cwd), branch)) = with_info(f, |i| (i.cwd.clone(), i.branch.clone())) else { continue };
        let low = cwd.to_lowercase().replace('/', "\\");
        if seen.contains(&cwd) || project_name(&cwd) == "No folder" || low.contains(r"\appdata\") || low.contains("icue-ai-chat") || !Path::new(&cwd).exists() { continue; }
        out.push(json!({ "cwd": cwd, "project": project_name(&cwd), "branch": branch }));
        seen.insert(cwd);
        if out.len() == 12 { break; }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn cleaning() {
        assert_eq!(clean("a <system-reminder>x\ny</system-reminder> b <b>c</b>"), "a  b <b>c</b>");
        assert_eq!(clean("<command-name>/x</command-name><ide_opened_file a=\"1\">z</ide_opened_file>hi < 3"), "hi < 3");
        assert_eq!(clean("<system-reminder>never closed"), "<system-reminder>never closed");
        assert_eq!(clean("é<local-command-stdout>é</local-command-stdout>é <command-9>"), "éé <command-9>");
    }
    #[test]
    fn checklist() {
        let mut p = None;
        let look = |p: &Option<Value>| p.as_ref().unwrap()["items"].as_array().unwrap().iter().map(|i| &i["status"].as_str().unwrap()[..1]).collect::<String>();
        update_plan(&mut p, &json!({ "advance": true }));
        assert!(p.is_none());
        update_plan(&mut p, &json!({ "intro": "Hi", "items": [{ "content": "a", "status": "in_progress" }, { "content": "b", "status": "pending" }, { "content": "c", "status": "odd" }, { "content": "d", "status": "pending" }] }));
        assert_eq!(look(&p), "ippp");
        update_plan(&mut p, &json!({ "advance": true }));
        assert_eq!(look(&p), "cipp");
        update_plan(&mut p, &json!({ "done": [2, 99, 0], "start": 4 }));
        assert_eq!(look(&p), "ccpi");
        update_plan(&mut p, &json!({ "start": 9 }));
        assert_eq!(look(&p), "ccpi");
        age_plan(&mut p); // a message in the middle of the work keeps the list
        assert_eq!((look(&p).as_str(), &p.as_ref().unwrap()["old"]), ("ccpi", &json!(true)));
        update_plan(&mut p, &json!({ "advance": true }));
        assert_eq!((look(&p).as_str(), &p.as_ref().unwrap()["old"]), ("ccic", &Value::Null));
        let done = RawValue::from_string(r#"[{"type":"tool_use","name":"mcp__ccd_turn__wrap_up","input":{"recap":"x"}}]"#.into()).unwrap();
        keep_plan(&mut p, Some(&done));
        assert_eq!(look(&p), "cccc");
        age_plan(&mut p);
        assert!(p.is_none());
    }
    #[test]
    fn following_a_file() {
        let p = std::env::temp_dir().join(format!("tail-{}", common::uuid()));
        std::fs::write(&p, "half\none\ntw").unwrap();
        let (mut t, mut got) = (Tail { at: 2 }, vec![]);
        t.read(&p, true, |l| got.push(String::from_utf8_lossy(l).into_owned())).unwrap();
        assert_eq!(got, ["one"]);
        std::fs::write(&p, "half\none\ntwo\nthree\n").unwrap();
        t.read(&p, false, |l| got.push(String::from_utf8_lossy(l).into_owned())).unwrap();
        assert_eq!(got, ["one", "two", "three"]);
        std::fs::remove_file(p).unwrap();
    }
}
