//! Audio Deck helper: gives the iCUE widget Windows' per-app volume, the song that is playing and the Spotify library,
//! on http://127.0.0.1:47815. Listens on loopback only.
#![windows_subsystem = "windows"]
mod media;
mod mixer;
mod process;
mod spotify;
mod tray;
mod typing;

use common::{field, wide, Conn, Req};
use serde::Serialize;
use serde_json::{json, Value};
use std::io::Write;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

static PORT: OnceLock<u16> = OnceLock::new();
static DEV_ORIGIN: OnceLock<String> = OnceLock::new();
pub static FAKE: OnceLock<String> = OnceLock::new();
pub fn port() -> u16 { *PORT.get().unwrap_or(&47815) }
pub fn testing() -> bool { FAKE.get().is_some() }

pub fn log(what: &str) {
    static LAST: Mutex<String> = Mutex::new(String::new());
    let mut last = LAST.lock().unwrap_or_else(|e| e.into_inner());
    if *last == what { return; } // the widget polls, so one fault would otherwise fill the file
    *last = what.into();
    let file = std::env::temp_dir().join("audio-deck-helper.log");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 200_000) { let _ = std::fs::remove_file(&file); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) { let _ = writeln!(f, "{} {what}", common::now_ms()); }
}

// iCUE can run several copies of the widget at once, so they share an answer for a moment.
struct Shared { text: Vec<u8>, at: Option<Instant>, rev: u32 }
static SHARED: Mutex<Shared> = Mutex::new(Shared { text: vec![], at: None, rev: 0 });
fn state(c: &mut Conn, headers: &str) {
    #[derive(Serialize)]
    struct State { mixer: mixer::Mix, media: Option<media::Song>, typing: typing::Typed }
    let mut s = SHARED.lock().unwrap_or_else(|e| e.into_inner());
    let typing = typing::read();
    if s.rev != typing.rev || s.at.is_none_or(|t| t.elapsed() >= Duration::from_millis(70)) {
        s.rev = typing.rev;
        s.text = serde_json::to_vec(&State { media: media::read(), mixer: mixer::read(), typing }).unwrap_or_default();
        s.at = Some(Instant::now());
    }
    let text = s.text.clone();
    drop(s);
    c.reply(200, headers, &text);
}

// Any web page can send requests to localhost. A page's own origin is always http(s), and a
// page hiding behind a sandboxed iframe says "null" but still can't fake the Qt user agent.
fn allowed(q: &Req) -> bool {
    let o = q.header("origin");
    if o.get(..4).is_some_and(|h| h.eq_ignore_ascii_case("http")) { return DEV_ORIGIN.get().is_some_and(|d| d == o); }
    q.header("user-agent").contains("QtWebEngine")
}

fn handle(q: &Req, c: &mut Conn) {
    let (path, query, host) = (q.path(), q.url.split_once('?').map_or("", |u| u.1), q.header("host"));
    let own = host == format!("127.0.0.1:{}", port());
    if !own && host != format!("localhost:{}", port()) { return c.reply(403, "", b""); }

    // The Spotify sign-in pages are for a normal browser, so they get their own checks.
    if own && (path == "/spotify" || path == "/callback") {
        let safe = "X-Frame-Options: DENY\r\nCache-Control: no-store\r\nReferrer-Policy: no-referrer\r\n";
        let body = String::from_utf8_lossy(&q.body);
        return match spotify::setup(path, query, (q.method == "POST" && !q.too_big && body.len() < 4096).then_some(&body)) {
            spotify::Setup::Go(to) => c.reply(303, &format!("{safe}Location: {to}\r\n"), b""),
            spotify::Setup::Page(p) => c.reply(200, &format!("{safe}Content-Type: text/html; charset=utf-8\r\n"), p.as_bytes()),
        };
    }
    if !allowed(q) { log(&format!("refused origin={} ua={}", q.header("origin"), q.header("user-agent"))); return c.reply(403, "", b""); }
    let origin = match q.header("origin") { "" => "null", o => o };
    let cors = format!("Access-Control-Allow-Origin: {origin}\r\nAccess-Control-Allow-Headers: Content-Type\r\nAccess-Control-Allow-Private-Network: true\r\nAccess-Control-Max-Age: 600\r\nCache-Control: no-store\r\n");
    if q.method == "OPTIONS" { return c.reply(204, &cors, b""); }
    let json = format!("{cors}Content-Type: application/json; charset=utf-8\r\n");

    let out = match (q.method.as_str(), path) {
        ("GET", "/state") => return state(c, &json),
        ("GET", "/library") => {
            let get = |n| field(query, n).unwrap_or_default();
            return c.reply(200, &json, spotify::browse(&get("view"), &get("uri"), &get("q"), get("offset").parse().unwrap_or(0)).as_bytes());
        }
        ("GET", "/art") => { let (key, src) = media::art(); json!({ "key": key, "src": src }) }
        ("GET", "/cover") => {
            let url = field(query, "u").unwrap_or_default();
            return match spotify::cover(&url) {
                Some((mime, bytes)) => c.reply(200, &format!("{cors}Content-Type: {mime}\r\n"), &bytes),
                None => c.reply(404, &cors, b""),
            };
        }
        ("GET", "/outputs") => json!({ "items": mixer::outputs() }),
        ("POST", "/volume" | "/media" | "/play" | "/queue" | "/connect" | "/type" | "/output") if !q.too_big => {
            let b: Value = if q.body.is_empty() { json!({}) } else { match serde_json::from_slice(&q.body) { Ok(b @ Value::Object(_)) => b, _ => return c.reply(400, &cors, b"") } };
            let (text, yes) = (|n: &str| b[n].as_str(), |n: &str| b[n] == true);
            match path {
                "/volume" => json!({ "ok": mixer::set(text("id").unwrap_or(""), b["v"].as_f64().map(|v| v as f32), b["m"].as_bool()) }),
                "/media" => json!({ "ok": media::command(text("cmd").unwrap_or(""), b["to"].as_f64()) }),
                "/output" => json!({ "ok": mixer::choose(text("id").unwrap_or("")) }),
                "/type" => typing::ask(yes("open"), yes("close"), text("text")),
                "/connect" => { if !testing() { tray::open(&format!("http://127.0.0.1:{}/spotify", port())); } json!({ "ok": true }) }
                _ => {
                    let link = text("uri").unwrap_or("");
                    let r = if path == "/queue" { spotify::queue(link) } else { spotify::play(link, text("context"), b["list"].as_array().map(|l| l.iter().map(|u| u.as_str().unwrap_or("")).collect())) };
                    media::refresh();
                    r
                }
            }
        }
        _ => return c.reply(404, &cors, b""),
    };
    SHARED.lock().unwrap_or_else(|e| e.into_inner()).at = None;
    c.reply(200, &json, out.to_string().as_bytes());
}

fn main() {
    for a in std::env::args().skip(1) { // these three are for tests
        if let Some(o) = a.strip_prefix("--dev-origin=") { let _ = DEV_ORIGIN.set(o.into()); }
        if let Some(p) = a.strip_prefix("--port=").and_then(|p| p.parse().ok()) { let _ = PORT.set(p); }
        if let Some(f) = a.strip_prefix("--fake-spotify=").filter(|f| f.starts_with("http://127.0.0.1:")) { let _ = FAKE.set(f.into()); }
    }
    use windows_sys::Win32::{Foundation::*, System::Threading::CreateMutexW, UI::WindowsAndMessaging::*};
    // The same name as the C# version, so the two never run together.
    let name = if port() == 47815 { "AudioDeckHelper".into() } else { format!("AudioDeckHelper-{}", port()) };
    unsafe { CreateMutexW(std::ptr::null(), 1, wide(&name).as_ptr()); if GetLastError() == ERROR_ALREADY_EXISTS { return; } }
    let listener = match std::net::TcpListener::bind(("127.0.0.1", port())) {
        Ok(l) => l,
        Err(e) => { log(&e.to_string()); unsafe { MessageBoxW(std::ptr::null_mut(), wide(&format!("Audio Deck helper could not start:\n{e}")).as_ptr(), wide("Audio Deck").as_ptr(), MB_OK); } return; }
    };
    common::stay_out_of_the_way();
    if let Err(e) = unsafe { windows::Win32::System::Com::CoIncrementMTAUsage() } { log(&format!("com: {e}")); } // so every thread may use the audio objects
    common::go(move || common::serve(listener, 16383, handle));
    tray::run();
}
