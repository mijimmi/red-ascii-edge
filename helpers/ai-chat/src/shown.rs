//! Pictures an agent puts in its replies: files sent with SendUserFile, and ![pictures](path) in the text.
//! Also the ones the user sent in Claude desktop, which are read back from the chat's own log.
//! The widget only ever gets an id made here, so it can't ask for a file no reply pointed to.
//! Nothing is fetched from the web or from other computers: a picture address can carry data out.
use crate::images::detect_kind;
use serde_json::{json, Map, Value};
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Component, Path, PathBuf, Prefix};
use std::sync::Mutex;
use std::time::SystemTime;

const MAX_BYTES: u64 = 25 * 1024 * 1024;
const MAX_KNOWN: usize = 500;

#[derive(PartialEq, Eq, Hash, Clone)]
enum Stamp {
    File(PathBuf, SystemTime, u64), // a file that changes gets a new id, so the widget never shows an old copy
    Log(PathBuf, u64, usize),       // where the line starts, and which of its pictures
}
static KNOWN: Mutex<Option<HashMap<Stamp, String>>> = Mutex::new(None);

fn kind(start: &[u8], file: &Path) -> Option<&'static str> {
    if let Some((_, mime)) = detect_kind(start) { return Some(mime); }
    let svg = file.extension().is_some_and(|e| e.eq_ignore_ascii_case("svg")) && String::from_utf8_lossy(start).contains("<svg");
    svg.then_some("image/svg+xml")
}
fn looks_like_picture(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, e)| ["png", "jpg", "jpeg", "gif", "webp", "svg"].contains(&e.to_ascii_lowercase().as_str()))
}

/// The targets of ![name](target), as written. The widget finds them in the same way.
fn targets(text: &str) -> Vec<&str> {
    let (mut out, mut rest) = (vec![], text);
    while let Some(i) = rest.find("![") {
        rest = &rest[i + 2..];
        let Some(end) = rest.find([']', '\n']).filter(|e| rest[*e..].starts_with("](")) else { continue };
        let (from, mut depth) = (end + 2, 1);
        for (j, c) in rest[from..].char_indices() {
            match c { '\n' => break, '(' => depth += 1, ')' => depth -= 1, _ => {} }
            if depth == 0 { if j > 0 { out.push(&rest[from..from + j]); } rest = &rest[from + j..]; break; }
        }
    }
    out
}

/// Where a target may be on this PC, best guess first. None for the web and for other computers.
fn places(target: &str, bases: &[PathBuf]) -> Option<Vec<PathBuf>> {
    let mut t = target.trim();
    if let Some((path, title)) = t.split_once(" \"") { if title.ends_with('"') { t = path.trim(); } }
    t = t.strip_prefix('<').and_then(|t| t.strip_suffix('>')).unwrap_or(t);
    if t.get(..7).is_some_and(|s| s.eq_ignore_ascii_case("file://")) { t = &t[7..]; if !t.starts_with('/') { return None; } }
    let mut out = vec![];
    for t in [t.to_string(), crate::unescape(t)] {
        let mut t = t.replace('/', "\\");
        let b = t.as_bytes();
        if b.len() > 2 && b[0] == b'\\' && b[1].is_ascii_alphabetic() {
            if b[2] == b':' { t.remove(0); } // /C:/x
            else if b[2] == b'\\' { t = format!("{}:{}", &t[1..2], &t[2..]); } // /c/x
        }
        let p = Path::new(&t);
        match p.components().next() {
            Some(Component::Prefix(d)) if matches!(d.kind(), Prefix::Disk(_)) && p.is_absolute() => out.push(p.to_path_buf()),
            Some(Component::Prefix(_) | Component::RootDir) | None => return None,
            _ if t.contains(':') => return None, // https:, data: and the like
            _ => out.extend(bases.iter().map(|b| b.join(p))),
        }
    }
    Some(out)
}

/// The id for a picture file, or why it can't be shown.
fn register(target: &str, bases: &[PathBuf]) -> Result<String, &'static str> {
    let places = places(target, bases).ok_or("web")?;
    let (file, meta) = places.into_iter().find_map(|p| std::fs::metadata(&p).ok().filter(|m| m.is_file()).map(|m| (p, m))).ok_or("missing")?;
    if meta.len() > MAX_BYTES { return Err("big"); }
    id_for(Stamp::File(file.clone(), meta.modified().unwrap_or(SystemTime::UNIX_EPOCH), meta.len()), || {
        let mut start = vec![];
        std::fs::File::open(&file).and_then(|f| f.take(4096).read_to_end(&mut start)).map_err(|_| "missing")?;
        kind(&start, &file).map(drop).ok_or("odd")
    })
}
fn id_for(stamp: Stamp, check: impl FnOnce() -> Result<(), &'static str>) -> Result<String, &'static str> {
    let mut known = KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    let known = known.get_or_insert_default();
    if let Some(id) = known.get(&stamp) { return Ok(id.clone()); }
    check()?;
    if known.len() >= MAX_KNOWN { known.clear(); }
    let id = common::uuid();
    known.insert(stamp, id.clone());
    Ok(id)
}

/// Notes on a user's message where its pictures are. They can be big, so they stay in the log until asked for.
pub fn with_pictures(mut m: Value, log: &Path, line: u64, count: usize) -> Value {
    if count > 0 { m["log"] = json!([log.to_string_lossy(), line, count.min(20)]); }
    m
}
fn from_log(log: &Path, line: u64, n: usize) -> Option<(&'static str, Vec<u8>)> {
    let mut f = std::fs::File::open(log).ok()?;
    f.seek(SeekFrom::Start(line)).ok()?;
    let mut raw = vec![];
    BufReader::new(f.take(4 * MAX_BYTES)).read_until(b'\n', &mut raw).ok()?;
    let e: Value = serde_json::from_slice(&raw).ok()?;
    let list = e["message"]["content"].as_array().or(e["attachment"]["prompt"].as_array())?;
    let bytes = unbase64(list.iter().filter(|b| b["type"] == "image").nth(n)?["source"]["data"].as_str()?)?;
    Some((detect_kind(&bytes)?.1, bytes))
}
fn unbase64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c { b'A'..=b'Z' => c - b'A', b'a'..=b'z' => c - b'a' + 26, b'0'..=b'9' => c - b'0' + 52, b'+' => 62, b'/' => 63, b'=' => break, b'\n' | b'\r' => continue, _ => return None };
        n = n << 6 | v as u32;
        bits += 6;
        if bits >= 8 { bits -= 8; out.push((n >> bits) as u8); n &= (1 << bits) - 1; }
    }
    Some(out)
}

/// The picture behind an id. It is checked again, as the file may have been replaced since.
pub fn read(id: &str) -> Option<(&'static str, Vec<u8>)> {
    let stamp = KNOWN.lock().unwrap_or_else(|e| e.into_inner()).as_ref()?.iter().find(|(_, i)| *i == id)?.0.clone();
    let file = match stamp { Stamp::File(f, ..) => f, Stamp::Log(log, line, n) => return from_log(&log, line, n) };
    if std::fs::metadata(&file).ok()?.len() > MAX_BYTES { return None; }
    let bytes = std::fs::read(&file).ok()?;
    Some((kind(&bytes[..bytes.len().min(4096)], &file)?, bytes))
}

fn entry(target: &str, bases: &[PathBuf]) -> Value {
    let name = target.trim_end_matches(['>', '"']).rsplit(['/', '\\']).next().unwrap_or(target);
    match register(target, bases) { Ok(id) => json!({ "id": id, "name": name }), Err(why) => json!({ "why": why, "name": name }) }
}

/// Gets messages ready for the widget. `pics` holds the pictures in the text, `sent` the ones sent as files.
/// `images` holds the user's own. `files`, `bases` and `log` stay inside the helper.
pub fn dress(mut m: Value, cwd: &Value) -> Value {
    let Some(o) = m.as_object_mut() else { return m };
    let (files, bases, log) = (o.remove("files"), o.remove("bases"), o.remove("log"));
    if let Some((file, line, count)) = log.as_ref().and_then(|l| Some((PathBuf::from(l[0].as_str()?), l[1].as_u64()?, l[2].as_u64()? as usize))) {
        let ids: Vec<Value> = (0..count).filter_map(|n| id_for(Stamp::Log(file.clone(), line, n), || Ok(())).ok()).map(Value::from).collect();
        o.insert("images".into(), ids.into());
    }
    if o.get("role").is_none_or(|r| r != "assistant") { return m; }
    let list = bases.as_ref().and_then(Value::as_array).cloned().unwrap_or_else(|| vec![cwd.clone()]);
    let bases: Vec<PathBuf> = list.iter().filter_map(Value::as_str).filter(|b| !b.is_empty()).map(PathBuf::from).collect();
    let pics: Map<String, Value> = targets(o.get("text").and_then(Value::as_str).unwrap_or("")).into_iter().take(20).map(|t| (t.to_string(), entry(t, &bases))).collect();
    let sent: Vec<Value> = files.as_ref().and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str).filter(|f| looks_like_picture(f)).take(20).map(|f| entry(f, &bases)).collect();
    if !pics.is_empty() { o.insert("pics".into(), pics.into()); }
    if !sent.is_empty() { o.insert("sent".into(), sent.into()); }
    m
}
pub fn dress_all(list: Vec<Value>, cwd: &Value) -> Vec<Value> { list.into_iter().map(|m| dress(m, cwd)).collect() }

/// The picture files of a SendUserFile call.
pub fn sent_files(input: &Value) -> Vec<Value> {
    input["files"].as_array().into_iter().flatten().filter(|f| f.as_str().is_some_and(looks_like_picture)).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn finding_targets() {
        assert_eq!(targets("a ![x](one.png) b ![](C:\\a (1)\\b.png)\n![no] (x) ![cut](off\n) ![é](é.png)"), ["one.png", "C:\\a (1)\\b.png", "é.png"]);
        assert_eq!(targets("[link](a.png) ![]() ![x"), Vec::<&str>::new());
    }
    #[test]
    fn only_this_pc() {
        let b = [PathBuf::from(r"C:\base")];
        for bad in ["https://x.test/a.png", "http://x/a.png", "data:image/png;base64,AA", r"\\host\share\a.png", "//host/share/a.png", "file://host/share/a.png", r"\\?\C:\a.png", r"\\.\pipe\x", "file:////host/share/a.png", "%5C%5Chost/share/a.png", "/%5Chost/share/a.png", "C:a.png", "\\a.png", ""] {
            assert!(places(bad, &b).is_none(), "{bad}");
        }
        for (t, want) in [("C:\\x\\a.png", r"C:\x\a.png"), ("C:/x/a.png \"title\"", r"C:\x\a.png"), ("file:///C:/x/a.png", r"C:\x\a.png"), ("/C:/x/a.png", r"C:\x\a.png"), ("/c/x/a.png", r"c:\x\a.png"), ("<C:/x y/a.png>", r"C:\x y\a.png"), ("img/a.png", r"C:\base\img\a.png")] {
            assert_eq!(places(t, &b).unwrap()[0], PathBuf::from(want), "{t}");
        }
        assert_eq!(places("file:///C:/x%20y/a.png", &b).unwrap()[1], PathBuf::from(r"C:\x y\a.png"));
    }
    #[test]
    fn pictures_from_the_log() {
        for n in 0..5 { let b = &b"\x89PNG\xff"[..n]; assert_eq!(unbase64(&common::base64(b, false)).unwrap(), b); }
        assert!(unbase64("a*b").is_none());
        let f = std::env::temp_dir().join(format!("log-{}", common::uuid()));
        let line = |p: &[u8]| json!({ "message": { "content": [{ "type": "text", "text": "x" }, { "type": "image", "source": { "data": "" } }, { "type": "image", "source": { "data": common::base64(p, false) } }] } }).to_string();
        std::fs::write(&f, format!("first\n{}\n{}\n", line(b"GIF89a..."), line(b"plain text"))).unwrap();
        assert_eq!(from_log(&f, 6, 1).unwrap(), ("image/gif", b"GIF89a...".to_vec()));
        assert!(from_log(&f, 6, 0).is_none() && from_log(&f, 6, 2).is_none() && from_log(&f, 0, 1).is_none());
        assert!(from_log(&f, 7 + line(b"GIF89a...").len() as u64, 1).is_none());
        let m = dress(with_pictures(json!({ "role": "user", "text": "" }), &f, 6, 2), &Value::Null);
        assert!(m.get("log").is_none());
        assert_eq!(read(m["images"][1].as_str().unwrap()).unwrap().0, "image/gif");
        std::fs::remove_file(f).unwrap();
    }
    #[test]
    fn dressing() {
        let d = std::env::temp_dir().join(format!("shown-{}", common::uuid()));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::write(d.join("a.png"), b"\x89PNG\r\n\x1a\nrest").unwrap();
        std::fs::write(d.join("key.png"), b"secret text").unwrap();
        std::fs::write(d.join("v.svg"), b"<svg xmlns='x'/>").unwrap();
        let m = dress(json!({ "role": "assistant", "text": "![a](a.png) ![k](key.png) ![w](https://x.test/a.png)", "files": ["a.png", "gone.jpg", "v.svg"], "bases": [d.to_str()] }), &Value::Null);
        assert!(m.get("files").is_none() && m.get("bases").is_none());
        let id = m["pics"]["a.png"]["id"].as_str().unwrap();
        assert_eq!(read(id).unwrap().0, "image/png");
        assert_eq!((m["pics"]["key.png"]["why"].as_str(), m["pics"]["https://x.test/a.png"]["why"].as_str()), (Some("odd"), Some("web")));
        assert_eq!((m["sent"][0]["id"].as_str(), m["sent"][1]["why"].as_str()), (Some(id), Some("missing")));
        assert_eq!(read(m["sent"][2]["id"].as_str().unwrap()).unwrap().0, "image/svg+xml");
        std::fs::write(d.join("a.png"), b"now it is text").unwrap();
        assert!(read(id).is_none() && read("nope").is_none());
        assert!(dress(json!({ "role": "user", "text": "![a](a.png)" }), &json!(d.to_str())).get("pics").is_none());
        std::fs::remove_dir_all(d).unwrap();
    }
}
