//! Regular chats from the Claude desktop app (the ones that are not Claude Code), read only.
//! The app keeps its chat list and some opened chats in its local web storage. Only that is read, never its logins,
//! and nothing is asked from Claude's servers. So a chat's messages are there only if the app has saved them.
//! The storage is Chromium's IndexedDB: LevelDB files, with large values beside them as plain files.
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/* ---------- bytes ---------- */
/// Every read is checked, because the app may be writing a file while it is read here.
struct Bytes<'a> { b: &'a [u8], at: usize }
impl<'a> Bytes<'a> {
    fn new(b: &'a [u8]) -> Self { Bytes { b, at: 0 } }
    fn done(&self) -> bool { self.at >= self.b.len() }
    fn u8(&mut self) -> Option<u8> { let v = *self.b.get(self.at)?; self.at += 1; Some(v) }
    fn take(&mut self, n: usize) -> Option<&'a [u8]> { let v = self.b.get(self.at..self.at.checked_add(n)?)?; self.at += n; Some(v) }
    fn le(&mut self, n: usize) -> Option<u64> { Some(self.take(n)?.iter().rev().fold(0, |a, b| a << 8 | *b as u64)) }
    fn varint(&mut self) -> Option<usize> {
        let mut n = 0u64;
        for shift in (0..64).step_by(7) {
            let c = self.u8()?;
            n |= ((c & 127) as u64) << shift;
            if c < 128 { return usize::try_from(n).ok(); }
        }
        None
    }
    fn sized(&mut self) -> Option<&'a [u8]> { let n = self.varint()?; self.take(n) }
}

fn unsnappy(b: &[u8]) -> Option<Vec<u8>> {
    let mut r = Bytes::new(b);
    let size = r.varint().filter(|n| *n <= 64_000_000)?;
    let mut out = Vec::with_capacity(size);
    while !r.done() {
        let t = r.u8()? as usize;
        let (len, back) = match t & 3 {
            0 => {
                let n = t >> 2;
                let len = if n < 60 { n } else { r.le(n - 59)? as usize } + 1;
                out.extend_from_slice(r.take(len)?);
                continue;
            }
            1 => ((t >> 2 & 7) + 4, (t >> 5) << 8 | r.u8()? as usize),
            2 => ((t >> 2) + 1, r.le(2)? as usize),
            _ => ((t >> 2) + 1, r.le(4)? as usize),
        };
        if back == 0 || back > out.len() || out.len() + len > size { return None; }
        for _ in 0..len { out.push(out[out.len() - back]); }
    }
    (out.len() == size).then_some(out)
}

/* ---------- JavaScript values ---------- */
/// Reads V8's serialized form into JSON. Things JSON has no word for become null.
struct Js<'a> { r: Bytes<'a>, objects: Vec<usize>, again: bool, left: usize }
impl Js<'_> {
    fn read(b: &[u8]) -> Option<Value> {
        let mut r = Bytes::new(b);
        while r.b.get(r.at) == Some(&0xff) { r.at += 1; r.varint()?; if r.b.get(r.at) == Some(&0xfe) { r.take(13)?; } } // the browser's header, then V8's
        Js { r, objects: vec![], again: false, left: 3_000_000 }.value(0)
    }
    fn tag(&mut self) -> Option<u8> { loop { match self.r.u8()? { 0 => {} b'?' => { self.r.varint()?; } t => return Some(t) } } }
    fn peek(&mut self) -> Option<u8> { let t = self.tag()?; self.r.at -= 1; Some(t) }
    fn text(&mut self, tag: u8) -> Option<String> {
        let b = self.r.sized()?;
        Some(match tag {
            b'"' => b.iter().map(|c| *c as char).collect(),
            b'c' => String::from_utf16_lossy(&b.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect::<Vec<_>>()),
            _ => String::from_utf8_lossy(b).into_owned(),
        })
    }
    fn fields(&mut self, end: u8, depth: usize) -> Option<Map<String, Value>> {
        let mut m = Map::new();
        while self.peek()? != end {
            let k = self.value(depth)?;
            let v = self.value(depth)?;
            m.insert(k.as_str().map_or_else(|| k.to_string(), String::from), v);
        }
        self.tag()?;
        self.r.varint()?;
        Some(m)
    }
    fn number(&mut self) -> Option<Value> { Some(json!(f64::from_bits(self.r.le(8)?))) }
    fn value(&mut self, depth: usize) -> Option<Value> {
        self.left = self.left.checked_sub(1)?;
        if depth > 100 { return None; }
        let tag = self.tag()?;
        let at = self.r.at - 1;
        if !self.again && matches!(tag, b'o' | b'A' | b'a' | b'D' | b'y' | b'x' | b'n' | b'z' | b's' | b'R' | b';' | b'\'' | b'B') { self.objects.push(at); }
        Some(match tag {
            b'_' | b'0' | b'-' => Value::Null,
            b'T' | b'y' => true.into(),
            b'F' | b'x' => false.into(),
            b'I' => { let n = self.r.varint()? as i64; ((n >> 1) ^ -(n & 1)).into() }
            b'U' => self.r.varint()?.into(),
            b'N' | b'D' | b'n' => self.number()?,
            b'Z' | b'z' => { let n = self.r.varint()? >> 1; self.r.take(n)?; Value::Null }
            b'"' | b'c' | b'S' => self.text(tag)?.into(),
            b's' => { let t = self.tag()?; self.text(t)?.into() }
            b'R' => { let t = self.tag()?; self.text(t)?; self.r.varint()?; Value::Null }
            b'B' => { self.r.sized()?; Value::Null }
            b'^' => { // an object that was written before: read it once more from there
                let from = *self.objects.get(self.r.varint()?)?;
                let (back, was) = (std::mem::replace(&mut self.r.at, from), std::mem::replace(&mut self.again, true));
                let v = self.value(depth + 1)?;
                (self.r.at, self.again) = (back, was);
                v
            }
            b'o' => self.fields(b'{', depth + 1)?.into(),
            b'A' => {
                let n = self.r.varint()?;
                let mut out = vec![];
                for _ in 0..n { out.push(self.value(depth + 1)?); }
                self.fields(b'$', depth + 1)?;
                self.r.varint()?;
                out.into()
            }
            b'a' => { self.r.varint()?; let m = self.fields(b'@', depth + 1)?; self.r.varint()?; m.into_iter().map(|(_, v)| v).collect::<Vec<_>>().into() }
            b';' | b'\'' => {
                let end = if tag == b';' { b':' } else { b',' };
                while self.peek()? != end { self.value(depth + 1)?; }
                self.tag()?;
                self.r.varint()?;
                Value::Null
            }
            _ => return None,
        })
    }
}
/// A stored value, which may be compressed. A value that only points to a file gives nothing.
fn stored(b: &[u8]) -> Option<Value> {
    match b { [0xff, 0x11, 2, rest @ ..] => Js::read(&unsnappy(rest)?), [0xff, 0x11, ..] => None, _ => Js::read(b) }
}

/* ---------- LevelDB ---------- */
type Put<'a> = &'a mut dyn FnMut(&[u8], u64, Option<&[u8]>);
fn read_log(b: &[u8], put: Put) -> Option<()> {
    let (mut r, mut whole) = (Bytes::new(b), vec![]);
    while !r.done() {
        let left = 32768 - r.at % 32768;
        if left < 7 { r.take(left)?; continue; }
        r.take(4)?;
        let (len, kind) = (r.le(2)? as usize, r.u8()?);
        if kind == 0 { r.take(left - 7)?; continue; }
        let part = r.take(len)?;
        if kind == 1 || kind == 2 { whole.clear(); }
        whole.extend_from_slice(part);
        if kind == 1 || kind == 4 { let _ = read_batch(&whole, put); }
    }
    Some(())
}
fn read_batch(b: &[u8], put: Put) -> Option<()> {
    let mut r = Bytes::new(b);
    let (first, count) = (r.le(8)?, r.le(4)?);
    for i in 0..count {
        let (live, key) = (r.u8()? == 1, r.sized()?);
        let v = if live { Some(r.sized()?) } else { None };
        put(key, first + i, v);
    }
    Some(())
}
fn read_block(b: &[u8], handle: &mut Bytes, each: &mut dyn FnMut(&[u8], &[u8])) -> Option<()> {
    let (at, size) = (handle.varint()?, handle.varint()?);
    let raw = b.get(at..at.checked_add(size)?)?;
    let open = match b.get(at + size)? { 0 => raw.to_vec(), 1 => unsnappy(raw)?, _ => return None };
    let restarts = Bytes { b: &open, at: open.len().checked_sub(4)? }.le(4)? as usize;
    let mut r = Bytes::new(open.get(..open.len().checked_sub(restarts.checked_mul(4)?.checked_add(4)?)?)?);
    let mut key = vec![];
    while !r.done() {
        let (same, more, len) = (r.varint()?, r.varint()?, r.varint()?);
        key.truncate(same);
        key.extend_from_slice(r.take(more)?);
        each(&key, r.take(len)?);
    }
    Some(())
}
fn read_table(b: &[u8], put: Put) -> Option<()> {
    let mut foot = Bytes::new(b.get(b.len().checked_sub(48)?..)?);
    (foot.varint()?, foot.varint()?);
    read_block(b, &mut foot, &mut |_, handle| {
        let _ = read_block(b, &mut Bytes::new(handle), &mut |k, v| {
            let Some(cut) = k.len().checked_sub(8) else { return };
            let n = u64::from_le_bytes(k[cut..].try_into().unwrap());
            put(&k[..cut], n >> 8, (n & 255 == 1).then_some(v));
        });
    })
}
/// Whether a key belongs to a stored object, not to an index or to the database's own notes.
fn is_object(key: &[u8]) -> bool {
    let Some(f) = key.first().map(|b| *b as usize) else { return false };
    let at = 1 + (f >> 5) + 1 + (f >> 2 & 7) + 1;
    f & 3 == 0 && key.get(at) == Some(&1) && key[1..at].iter().any(|b| *b != 0)
}

/* ---------- chats ---------- */
#[derive(Clone)]
struct Row { id: String, title: String, summary: String, at: i64, leaf: String }
#[derive(Clone)]
struct Saved { id: String, at: i64, messages: Vec<Value> }
#[derive(Default)]
struct Found { listed: i64, rows: Vec<Row>, saved: Vec<Saved> }

fn text(v: &Value) -> String { v.as_str().unwrap_or("").to_string() }
/// The app keeps only the first 400 characters of a summary.
fn summary(v: &Value) -> String { let s = text(v); if s.chars().count() < 400 { s } else { format!("{}\u{2026}", s.trim_end()) } }
fn time(v: &Value) -> i64 { v.as_str().and_then(common::parse_iso).unwrap_or(0) }

/// The branch that ends in the newest message. Answers that were tried again leave other branches behind.
fn branch(all: &[Value]) -> Vec<Value> {
    let by: HashMap<&str, &Value> = all.iter().filter_map(|m| Some((m["uuid"].as_str()?, m))).collect();
    let mut next = all.iter().max_by_key(|m| m["index"].as_i64().unwrap_or(0));
    let mut out = vec![];
    while let Some(m) = next.filter(|_| out.len() < all.len()) {
        out.push(m);
        next = m["parent_message_uuid"].as_str().and_then(|p| by.get(p).copied());
    }
    out.into_iter().rev().filter_map(|m| {
        let mut said = m["content"].as_array().into_iter().flatten().filter(|b| b["type"] == "text").filter_map(|b| b["text"].as_str()).map(str::trim).filter(|t| !t.is_empty()).collect::<Vec<_>>().join("\n\n");
        let mine = m["sender"] == "human";
        if said.is_empty() && mine && ["files", "files_v2", "attachments"].iter().any(|k| m[k].as_array().is_some_and(|a| !a.is_empty())) { said = "(Sent a file)".into(); }
        if said.is_empty() { return None; }
        let (id, at) = (&m["uuid"], time(&m["created_at"]));
        Some(if mine { json!({ "id": id, "role": "user", "text": said, "at": at }) } else { json!({ "id": id, "role": "assistant", "app": "desk", "name": "Claude Chat", "text": said, "at": at }) })
    }).collect()
}
fn look(v: &Value) -> Found {
    let mut out = Found::default();
    if let (Some(id), Some(all)) = (v["conversationUuid"].as_str(), v["tree"]["messages"].as_array()) {
        out.saved.push(Saved { id: id.into(), at: v["conversationUpdatedAt"].as_f64().unwrap_or(0.0) as i64, messages: branch(all) });
    }
    for q in v["clientState"]["queries"].as_array().into_iter().flatten() {
        let data = &q["state"]["data"];
        if q["queryKey"][0] == "hub_transcript" {
            if let (Some(id), Some(all)) = (q["queryKey"][2]["uuid"].as_str(), data["messages"].as_array()) {
                let messages = branch(all);
                out.saved.push(Saved { id: id.into(), at: messages.last().map_or(0, |m| m["at"].as_i64().unwrap_or(0)), messages });
            }
        }
        if q["queryKey"][0] != "chat_conversation_list" { continue; }
        out.listed = v["timestamp"].as_f64().unwrap_or(0.0) as i64;
        let pages = data["pages"].as_array().map_or(std::slice::from_ref(data), Vec::as_slice);
        for c in pages.iter().flat_map(|p| p["data"].as_array().into_iter().flatten()) {
            let id = text(&c["uuid"]);
            if !crate::sessions::is_id(&id) || c["is_temporary"] == true || c["is_archived"] == true || out.rows.iter().any(|r| r.id == id) { continue; }
            out.rows.push(Row { id, title: text(&c["name"]), summary: summary(&c["summary"]), at: time(&c["updated_at"]), leaf: text(&c["current_leaf_message_uuid"]) });
        }
    }
    out
}

/// The app's storage folder. Where it is depends on how and when the app was installed, so the one used last wins.
fn root() -> Option<PathBuf> {
    let dirs = |p: PathBuf| std::fs::read_dir(p).into_iter().flatten().flatten().map(|d| d.path());
    let var = |k: &str| PathBuf::from(std::env::var_os(k).unwrap_or_default());
    let packaged = dirs(var("LOCALAPPDATA").join("Packages")).filter(|p| p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("Claude_"))).map(|p| p.join(r"LocalCache\Roaming\Claude"));
    dirs(var("LOCALAPPDATA").join("Claude-Data")).chain(packaged).chain([var("APPDATA").join("Claude")])
        .map(|p| p.join("IndexedDB")).filter_map(|p| Some((stamp(&p.join("https_claude.ai_0.indexeddb.leveldb"))?.0, p))).max().map(|(_, p)| p)
}
type Stamp = (SystemTime, u64);
fn stamp(p: &Path) -> Option<Stamp> { let m = std::fs::metadata(p).ok()?; Some((m.modified().ok()?, m.len())) }
fn files(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if f.file_type().is_ok_and(|t| t.is_dir()) { if depth > 0 { files(&f.path(), depth - 1, out); } } else { out.push(f.path()); }
    }
}

struct Entry { key: Vec<u8>, seq: u64, found: Option<Arc<Found>> }
/// What each file held, so a file is read again only after it changed.
static SEEN: Mutex<Option<HashMap<PathBuf, (Stamp, Arc<Vec<Entry>>)>>> = Mutex::new(None);
fn read_file(p: &Path) -> Vec<Entry> {
    let (Ok(b), mut out) = (std::fs::read(p), vec![]) else { return vec![] };
    let mut put = |key: &[u8], seq: u64, v: Option<&[u8]>| {
        if !is_object(key) { return; }
        let found = v.and_then(|v| { let mut r = Bytes::new(v); r.varint()?; stored(&v[r.at..]) }).map(|v| Arc::new(look(&v)));
        out.push(Entry { key: key.to_vec(), seq, found });
    };
    match p.extension().and_then(|e| e.to_str()) {
        Some("log") => { let _ = read_log(&b, &mut put); }
        Some("ldb") => { let _ = read_table(&b, &mut put); }
        None => if let Some(v) = stored(&b) { out.push(Entry { key: vec![], seq: 0, found: Some(Arc::new(look(&v))) }); }
        _ => {}
    }
    out
}
fn all(root: &Path) -> (Vec<Row>, Vec<Saved>) {
    let (mut table, mut large) = (vec![], vec![]);
    files(&root.join("https_claude.ai_0.indexeddb.leveldb"), 0, &mut table);
    table.retain(|p| p.extension().is_some_and(|e| e == "log" || e == "ldb"));
    files(&root.join("https_claude.ai_0.indexeddb.blob"), 2, &mut large);
    let mut seen = SEEN.lock().unwrap_or_else(|e| e.into_inner());
    let old = seen.take().unwrap_or_default();
    let mut new = HashMap::new();
    for p in table.into_iter().chain(large) {
        let Some(s) = stamp(&p) else { continue };
        let entries = match old.get(&p) { Some((was, e)) if *was == s => e.clone(), _ => Arc::new(read_file(&p)) };
        new.insert(p, (s, entries));
    }
    // The same key can be in several files. The highest number is the current one, and a deleted one has no value.
    let (mut current, mut found): (HashMap<&[u8], &Entry>, Vec<&Found>) = (HashMap::new(), vec![]);
    for e in new.values().flat_map(|(_, e)| e.iter()) {
        if e.key.is_empty() { found.extend(e.found.as_deref()); }
        else if current.get(&e.key[..]).is_none_or(|c| c.seq < e.seq) { current.insert(&e.key, e); }
    }
    found.extend(current.values().filter_map(|e| e.found.as_deref()));
    let rows = found.iter().filter(|f| !f.rows.is_empty()).max_by_key(|f| f.listed).map_or(vec![], |f| f.rows.clone());
    let saved = found.iter().flat_map(|f| f.saved.iter().cloned()).collect();
    *seen = Some(new);
    (rows, saved)
}

pub fn list_chats() -> Vec<Value> {
    let Some(root) = root() else { return vec![] };
    let mut rows = all(&root).0;
    rows.sort_by_key(|r| -r.at);
    rows.iter().take(20).map(|r| json!({ "id": r.id, "app": "desk", "live": false, "project": "Claude Chat", "title": name(r), "reply": r.summary, "at": r.at, "state": "replied" })).collect()
}
fn name(r: &Row) -> String { if r.title.is_empty() { "Untitled chat".into() } else { r.title.clone() } }

/// `state` is "all", "older" (newer messages exist) or "summary" (no messages are saved, only the app's summary).
pub struct Chat { pub title: String, pub state: &'static str, pub messages: Vec<Value> }
pub fn read_chat(id: &str) -> Option<Chat> {
    if !crate::sessions::is_id(id) { return None; }
    let (rows, saved) = all(&root()?);
    let row = rows.into_iter().find(|r| r.id == id);
    let best = saved.into_iter().filter(|s| s.id == id && !s.messages.is_empty()).max_by_key(|s| s.messages.last().and_then(|m| m["at"].as_i64()));
    let title = row.as_ref().map_or("Untitled chat".into(), name);
    let Some(mut best) = best else {
        let r = row?;
        let messages = if r.summary.is_empty() { vec![] } else { vec![json!({ "id": format!("summary-{id}"), "role": "assistant", "app": "desk", "name": "Summary", "text": r.summary, "at": r.at })] };
        return Some(Chat { title, state: "summary", messages });
    };
    let newest = row.is_none_or(|r| best.messages.iter().any(|m| m["id"] == r.leaf) || r.at < best.at + 60_000);
    best.messages.drain(..best.messages.len().saturating_sub(30));
    Some(Chat { title, state: if newest { "all" } else { "older" }, messages: best.messages })
}

/// Shows the chat in the Claude app, which then also saves its newest messages. The link format is Claude's own:
/// https://support.claude.com/en/articles/14729294-open-claude-desktop-with-a-link
pub fn open(id: &str) -> Result<(), String> {
    if !crate::sessions::is_id(id) { return Err("That chat was not found.".into()); }
    std::process::Command::new("explorer.exe").arg(format!("claude://claude.ai/chat/{id}")).spawn().map(drop).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn snappy() {
        assert_eq!(unsnappy(&[9, 8, b'a', b'b', b'c', 9, 3]).as_deref(), Some(&b"abcabcabc"[..])); // a copy that overlaps itself
        assert_eq!(unsnappy(&[9, 8, b'a', b'b', b'c', 9, 4]), None);
        assert_eq!(unsnappy(&[200, 200, 200, 200, 200, 1]), None);
    }
    #[test]
    fn js_values() {
        // { a: [1, -1, "é"], b: { c: true } , d: the same object as b }
        let b = b"\xff\x15\xfe\0\0\0\0\0\0\0\0\0\0\0\0\xff\x10o\"\x01aA\x03I\x02I\x01\"\x01\xe9$\0\x03\"\x01bo\"\x01cT{\x01\"\x01d^\x02{\x03";
        assert_eq!(Js::read(b), Some(json!({ "a": [1, -1, "é"], "b": { "c": true }, "d": { "c": true } })));
        for n in 0..b.len() { let _ = Js::read(&b[..n]); } // half written
        assert_eq!(Js::read(b"\xff\x10o\"\x01a^\0{\x01"), None); // an object inside itself
    }
    #[test]
    fn log_and_deletes() {
        let key = [0, 5, 1, 1, 9];
        let mut batch = vec![7, 0, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 1, 5];
        batch.extend(key); batch.extend([1, b'x', 0, 5]); batch.extend(key);
        let mut log = vec![0, 0, 0, 0, batch.len() as u8, 0, 1];
        log.extend(batch);
        let mut got = vec![];
        read_log(&log, &mut |k, s, v| got.push((k.to_vec(), s, v.map(<[u8]>::to_vec))));
        assert_eq!(got, [(key.to_vec(), 7, Some(vec![b'x'])), (key.to_vec(), 8, None)]);
        assert!(is_object(&key) && !is_object(&[0, 5, 1, 2, 9]) && !is_object(&[0, 0, 0, 0, 1]));
    }
    #[test]
    fn newest_branch() {
        let m = |id: &str, up: &str, i: i32, who: &str| json!({ "uuid": id, "parent_message_uuid": up, "index": i, "sender": who, "content": [{ "type": "thinking", "text": "no" }, { "type": "text", "text": id }] });
        let got = branch(&[m("q", "", 0, "human"), m("old", "q", 1, "assistant"), m("new", "q", 2, "assistant")]);
        assert_eq!(got.iter().map(|m| m["text"].as_str().unwrap()).collect::<Vec<_>>(), ["q", "new"]);
    }
}
