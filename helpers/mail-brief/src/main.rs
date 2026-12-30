//! Mail Brief helper: shows the widget what the Antigravity automation found in your mail, and remembers what you ticked off.
//! It never touches a mailbox. The automation writes brief\brief.json and this program reads it. Loopback only, token required.
#![windows_subsystem = "windows"]
use common::{chunk, same, wide, Conn, Req};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Condvar, Mutex, MutexGuard, OnceLock};
use std::time::Duration;

const OPEN: &str = "Access-Control-Allow-Origin: *\r\n"; // the iCUE page has an opaque origin, so the token is what grants access
const KEEP_DONE: i64 = 30 * 86_400_000;

static TOKEN: OnceLock<String> = OnceLock::new();
static CHANGED: Condvar = Condvar::new();
static STATE: Mutex<State> = Mutex::new(State { rev: 0, checked: 0, status: "waiting", brief: Value::Null, done: BTreeMap::new() });
struct State { rev: u64, checked: i64, status: &'static str, brief: Value, done: BTreeMap<String, i64> }
fn state() -> MutexGuard<'static, State> { STATE.lock().unwrap_or_else(|e| e.into_inner()) }

fn home() -> PathBuf { std::env::var_os("MAILBRIEF_HOME").map_or_else(|| PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("icue-mail-brief"), PathBuf::from) }
fn port() -> u16 { std::env::var("MAILBRIEF_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(47860) } // changed by tests only

/* ---------- the brief ---------- */

fn text(v: &Value, max: usize) -> String {
    v.as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect()
}
fn is_id(s: &str) -> bool { (8..=32).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit()) }
fn is_email(s: &str) -> bool { s.len() <= 254 && s.split('@').count() == 2 && !s.starts_with('@') && !s.ends_with('@') && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"@._%+-".contains(&b)) }
fn is_date(s: &str) -> bool { s.len() == 10 && s.bytes().enumerate().all(|(i, b)| if i == 4 || i == 7 { b == b'-' } else { b.is_ascii_digit() }) }

/// A model wrote this file after reading strangers' mail, so keep only the fields the widget knows, in the shape it expects.
fn clean(raw: &str) -> Option<Value> {
    let v: Value = serde_json::from_str(raw.get(raw.find('{')?..=raw.rfind('}')?)?).ok()?;
    let accounts: Vec<Value> = v["accounts"].as_array()?.iter().take(12)
        .map(|a| json!({ "email": Some(text(&a["email"], 254)).filter(|e| is_email(e)).unwrap_or_default(), "error": text(&a["error"], 80) })).collect();
    let mut seen = std::collections::HashSet::new();
    let items: Vec<Value> = v["items"].as_array()?.iter().filter_map(|i| {
        let (id, title, account) = (text(&i["id"], 40), text(&i["title"], 90), text(&i["account"], 254));
        let level = i["level"].as_str().filter(|l| ["act", "know"].contains(l))?;
        if title.is_empty() { return None; }
        // Without a real message ID there is nothing to open, but the item still has to be shown and ticked off.
        let link = is_id(&id) && is_email(&account);
        let key = if is_id(&id) { id } else { format!("{account} {title}") };
        if !seen.insert(key.clone()) { return None; }
        Some(json!({ "id": key, "link": link, "account": account, "level": level, "from": text(&i["from"], 60), "title": title, "summary": text(&i["summary"], 260),
            "due": Some(text(&i["due"], 10)).filter(|d| is_date(d)).unwrap_or_default(), "received": text(&i["received"], 25) }))
    }).take(100).collect();
    Some(json!({ "accounts": accounts, "items": items, "skipped": v["skipped"].as_u64().unwrap_or(0) }))
}

fn load() {
    let file = home().join(r"brief\brief.json");
    let read = std::fs::metadata(&file).ok().filter(|m| m.len() < 1 << 20).and_then(|m| Some((m.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?.as_millis() as i64, std::fs::read(&file).ok()?)));
    let mut s = state();
    match read {
        None => if s.brief.is_null() { s.status = "waiting"; },
        Some((when, b)) => match clean(&String::from_utf8_lossy(&b)) {
            Some(v) => { s.brief = v; s.checked = when; s.status = "ok"; }
            None => s.status = "bad", // keep showing the last good one
        },
    }
    s.rev += 1;
    CHANGED.notify_all();
}

/// Sleeps in Windows until something in the folder changes.
fn watch() {
    use windows_sys::Win32::{Foundation::INVALID_HANDLE_VALUE, Storage::FileSystem::*, System::Threading::*};
    let dir = wide(&home().join("brief").to_string_lossy());
    let h = unsafe { FindFirstChangeNotificationW(dir.as_ptr(), 0, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_LAST_WRITE | FILE_NOTIFY_CHANGE_SIZE) };
    loop {
        load();
        if h == INVALID_HANDLE_VALUE { std::thread::sleep(Duration::from_secs(30)); continue; }
        unsafe { WaitForSingleObject(h as _, INFINITE); }
        std::thread::sleep(Duration::from_millis(300)); // let the writer finish
        unsafe { FindNextChangeNotification(h as _); }
    }
}

fn snapshot(s: &State) -> String {
    let items: Vec<&Value> = s.brief["items"].as_array().map(|l| l.iter().filter(|i| !s.done.contains_key(i["id"].as_str().unwrap_or(""))).collect()).unwrap_or_default();
    format!("{}\n", json!({ "status": s.status, "checked": s.checked, "accounts": s.brief["accounts"], "skipped": s.brief["skipped"], "items": items }))
}

/* ---------- requests ---------- */

fn events(c: &mut Conn) {
    let Some(mut sock) = c.stream(&format!("{OPEN}Content-Type: application/x-ndjson\r\nCache-Control: no-store\r\n")) else { return };
    let mut sent = None;
    loop {
        let line = {
            let mut s = state();
            if sent == Some(s.rev) { s = CHANGED.wait_timeout(s, Duration::from_secs(8)).unwrap_or_else(|e| e.into_inner()).0; }
            if sent == Some(s.rev) { "\n".into() } else { sent = Some(s.rev); snapshot(&s) } // an empty line shows both sides are still there
        };
        if chunk(&mut sock, line.as_bytes()).is_err() { return; }
    }
}

fn act(b: &Value) -> Result<(), &'static str> {
    let id = b["id"].as_str().unwrap_or("");
    let mut s = state();
    let find = |s: &State, id: &str| s.brief["items"].as_array().and_then(|l| l.iter().find(|i| i["id"] == id).cloned());
    match b["type"].as_str().unwrap_or("") {
        "open" => {
            let i = find(&s, id).filter(|i| i["link"] == true).ok_or("That mail can't be opened from here.")?;
            drop(s);
            // Built from a checked ID and address, never from a link in a mail.
            let url = format!("https://mail.google.com/mail/?authuser={}#all/{id}", common::encode(i["account"].as_str().unwrap_or("")));
            use windows_sys::Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL};
            let r = unsafe { ShellExecuteW(std::ptr::null_mut(), wide("open").as_ptr(), wide(&url).as_ptr(), std::ptr::null(), std::ptr::null(), SW_SHOWNORMAL) };
            return if r as usize > 32 { Ok(()) } else { Err("Windows could not open the browser.") };
        }
        "done" => { find(&s, id).ok_or("That mail is no longer in the brief.")?; s.done.insert(id.into(), common::now_ms()); }
        "undo" => { s.done.remove(id); }
        _ => return Err("Unknown action."),
    }
    s.done.retain(|_, t| *t > common::now_ms() - KEEP_DONE);
    s.rev += 1;
    CHANGED.notify_all();
    std::fs::write(home().join("done.json"), json!(s.done).to_string()).map_err(|_| "Could not save that.")
}

fn handle(q: &Req, c: &mut Conn) {
    if ![format!("127.0.0.1:{}", port()), format!("localhost:{}", port())].contains(&q.header("host").to_string()) { return c.reply(403, "", b""); }
    if q.method == "OPTIONS" {
        return c.reply(204, &format!("{OPEN}Access-Control-Allow-Headers: x-token, content-type\r\nAccess-Control-Allow-Private-Network: true\r\nAccess-Control-Max-Age: 600\r\n"), b"");
    }
    if !same(q.header("x-token").as_bytes(), TOKEN.get().map_or("", |t| t).as_bytes()) { return c.reply(401, OPEN, b""); }
    match (q.method.as_str(), q.path()) {
        ("GET", "/events") => events(c),
        ("POST", "/action") if !q.too_big => {
            let out = match serde_json::from_slice(&q.body).map_err(|_| "Bad request.").and_then(|b| act(&b)) { Ok(()) => json!({ "ok": true }), Err(e) => json!({ "ok": false, "error": e }) };
            c.reply(200, &format!("{OPEN}Content-Type: application/json; charset=utf-8\r\n"), out.to_string().as_bytes());
        }
        _ => c.reply(404, OPEN, b""),
    }
}

fn main() {
    let cfg: Value = std::fs::read(home().join("config.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    // install.ps1 makes the token. Without one, nobody could be let in safely.
    let Some(token) = cfg["token"].as_str().filter(|t| t.len() >= 32) else { return };
    let _ = TOKEN.set(token.into());
    // Only one copy can hold the port, so a second one ends here.
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", port())) else { return };
    common::stay_out_of_the_way();
    let _ = std::fs::create_dir_all(home().join("brief"));
    state().done = std::fs::read(home().join("done.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    common::go(watch);
    common::serve(listener, 4096, handle);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn keeps_only_what_the_widget_knows() {
        let v = clean(r#"```json
        {"accounts":[{"email":"a@b.co","error":""},{"email":"x\" onload=","error":"Sign in again"}],"skipped":4,"items":[
          {"id":"19b2c3d4e5f60718","account":"a@b.co","level":"act","from":"Bank","title":" Pay\n the bill ","summary":"s","due":"2027-01-05","received":"2026-12-29T08:00","evil":"x"},
          {"id":"19b2c3d4e5f60718","account":"a@b.co","level":"know","title":"Same mail again"},
          {"id":"../../x","account":"a@b.co","level":"know","title":"No real ID","due":"soon"},
          {"id":"19b2c3d4e5f60719","account":"a@b.co","level":"urgent","title":"Unknown level"},
          {"id":"19b2c3d4e5f6071a","account":"a@b.co","level":"act","title":""}]}
        ```"#).unwrap();
        let items = v["items"].as_array().unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!((&items[0]["title"], &items[0]["link"], &items[0]["due"]), (&json!("Pay the bill"), &json!(true), &json!("2027-01-05")));
        assert!(items[0].get("evil").is_none());
        assert_eq!((&items[1]["link"], &items[1]["due"]), (&json!(false), &json!("")));
        assert_eq!(v["accounts"][1], json!({ "email": "", "error": "Sign in again" }));
        assert_eq!(v["skipped"], 4);
    }
    #[test] fn refuses_half_a_file() {
        for bad in ["", "{", r#"{"accounts":[]"#, r#"{"items":[]}"#, "}{"] { assert!(clean(bad).is_none(), "{bad}"); }
    }
}
