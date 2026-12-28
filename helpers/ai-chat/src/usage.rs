//! How much of each plan is used, from the apps' own commands (`claude -p /usage` and `agy usage`). Neither costs anything.
//! The programs are started directly: through Git Bash, "/usage" would turn into a file path and be sent to a model.
use crate::agents::{agy, claude, command, output};
use serde_json::{json, Value};
use std::sync::Mutex;
use std::time::{Duration, Instant};

/// "Current session: 85% used · 1h 48m of 5h · resets Dec 29, 2am (Asia/Shanghai)"
fn parse_claude(text: &str) -> Vec<Value> {
    text.lines().filter_map(|l| {
        let l = l.strip_prefix("Current ")?;
        let (week, l) = match l.strip_prefix("session") { Some(l) => (false, l), None => (true, l.strip_prefix("week")?) };
        let (models, l) = match l.strip_prefix(" (") { Some(l) => l.split_once(')')?, None => ("", l) };
        let (used, rest) = l.strip_prefix(": ")?.split_once("% used")?;
        let used: u32 = used.parse().ok()?;
        let name = if !week { "5 hours".into() } else if models.is_empty() || models == "all models" { "Week".into() } else { format!("Week, {models}") };
        let mut resets = rest.split_once("resets ").map_or("", |(_, r)| r.split('(').next().unwrap_or("")).to_string();
        let year = resets.match_indices(", 20").map(|(i, _)| i).find(|i| resets.get(i + 4..i + 6).is_some_and(|y| y.bytes().all(|b| b.is_ascii_digit())));
        if let Some(i) = year { resets.replace_range(i..i + 6, ""); }
        Some(json!({ "name": name, "used": used, "resets": resets.trim() }))
    }).collect()
}

/// "Dec 29, 2:30am" in this PC's time zone.
fn when(iso: &str) -> Option<String> {
    use windows_sys::Win32::{Foundation::{FILETIME, SYSTEMTIME}, System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime}};
    let t = (common::parse_iso(iso)? + 11_644_473_600_000) * 10_000; // Windows counts from 1601
    let (mut utc, mut here): (SYSTEMTIME, SYSTEMTIME) = unsafe { std::mem::zeroed() };
    let f = FILETIME { dwLowDateTime: t as u32, dwHighDateTime: (t >> 32) as u32 };
    if unsafe { FileTimeToSystemTime(&f, &mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &utc, &mut here) == 0 } { return None; }
    let month = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"][here.wMonth as usize - 1];
    let minutes = if here.wMinute == 0 { String::new() } else { format!(":{:02}", here.wMinute) };
    Some(format!("{month} {}, {}{minutes}{}", here.wDay, (here.wHour + 11) % 12 + 1, if here.wHour < 12 { "am" } else { "pm" }))
}
fn parse_agy(v: &Value) -> Vec<Value> {
    v["command"]["data"]["groups"].as_array().into_iter().flatten().flat_map(|g| {
        let group = g["name"].as_str().unwrap_or("");
        let group = match group.len().checked_sub(7).and_then(|i| group.get(i..).map(|e| (i, e))) { Some((i, e)) if e.eq_ignore_ascii_case(" models") => format!("{} models", &group[..i]), _ => group.into() };
        let mut list: Vec<Value> = g["buckets"].as_array().into_iter().flatten().filter(|b| b["disabled"] != true).map(|b| json!({
            "group": group,
            "name": match b["window"].as_str() { Some("5h") => "5 hours", Some("weekly") => "Week", _ => b["name"].as_str().unwrap_or("") },
            "used": ((1.0 - b["remaining_fraction"].as_f64().unwrap_or(0.0)) * 100.0 + 0.5).floor() as i64,
            "resets": b["reset_time"].as_str().and_then(when).unwrap_or_default(),
        })).collect();
        list.sort_by_key(|l| l["name"].as_str().unwrap_or("").to_lowercase());
        list
    }).collect()
}

type Kept = Mutex<Option<(Instant, Value)>>; // so repeated taps don't start more programs
static CLAUDE: Kept = Mutex::new(None);
static AGY: Kept = Mutex::new(None);
fn read(kept: &Kept, name: &str, ask: impl FnOnce() -> Result<Vec<Value>, String>) -> Value {
    let mut k = kept.lock().unwrap_or_else(|e| e.into_inner());
    if let Some((at, v)) = &*k { if at.elapsed() < Duration::from_secs(45) { return v.clone(); } }
    let at = Instant::now();
    match ask().and_then(|l| if l.is_empty() { Err("no limits in the answer".into()) } else { Ok(l) }) {
        Ok(limits) => { let v = json!({ "limits": limits }); *k = Some((at, v.clone())); v }
        Err(e) => {
            crate::log(&format!("{name} usage failed: {}", e.chars().take(300).collect::<String>()));
            json!({ "error": format!("Couldn't read {name}'s limits. Check that it's signed in, then try again.") })
        }
    }
}
fn ask(exe: &std::path::Path, args: &[&str]) -> Result<Value, String> {
    let mut c = command(exe);
    c.args(args).current_dir(std::env::temp_dir());
    let (ok, out, err) = output(c, Duration::from_secs(30)).map_err(|e| e.to_string())?;
    if ok { serde_json::from_str(&out).map_err(|e| e.to_string()) } else { Err(err) }
}
pub fn usage() -> Value {
    std::thread::scope(|s| {
        let a = s.spawn(|| read(&AGY, "Antigravity", || Ok(parse_agy(&ask(&agy(), &["usage", "--json"])?))));
        let c = read(&CLAUDE, "Claude", || Ok(parse_claude(ask(&claude(), &["-p", "/usage", "--model", "claude-haiku-5-5", "--output-format", "json", "--no-session-persistence", "--setting-sources", "", "--strict-mcp-config"])?["result"].as_str().unwrap_or(""))));
        json!({ "claude": c, "agy": a.join().unwrap_or(Value::Null) })
    })
}
