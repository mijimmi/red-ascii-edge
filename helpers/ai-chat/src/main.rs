//! Local helper for the AI Chat widget. Loopback only, token required.
//!   ai-chat-helper.exe             the helper
//!   ai-chat-helper.exe link        started by the Antigravity app, hands it the messages typed in the widget
//!   ai-chat-helper.exe relay-hook  used while a message is delivered to a Claude session
#![windows_subsystem = "windows"]
mod agents;
mod agy;
mod desk;
mod files;
mod images;
mod live;
mod sessions;
mod shown;
mod usage;
mod voice;

use agents::{Ask, Part, Stop};
use images::Attached;
use common::{Conn, Req};
use serde_json::{json, Map, Value};
use std::collections::HashSet;
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};

pub const NO_WINDOW: u32 = 0x0800_0000;
pub const JSON: &str = "Access-Control-Allow-Origin: *\r\nContent-Type: application/json\r\nCache-Control: no-store\r\n";

pub fn user() -> PathBuf { PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()) }
pub fn home() -> PathBuf { std::env::var_os("AICHAT_HOME").map_or_else(|| user().join("icue-ai-chat"), PathBuf::from) }
pub fn port() -> u16 { std::env::var("AICHAT_PORT").ok().and_then(|p| p.parse().ok()).unwrap_or(47850) } // changed by tests only
pub fn data() -> PathBuf { home().join("data") }
fn blank() -> PathBuf { data().join("no-project") } // empty working folder for chats without a project

pub fn log(what: &str) {
    let file = data().join("helper.log");
    if std::fs::metadata(&file).is_ok_and(|m| m.len() > 200_000) { let _ = std::fs::remove_file(&file); }
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(file) { let _ = writeln!(f, "{} {what}", common::now_ms()); }
}
pub fn is_model(s: &str) -> bool { (1..=80).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b)) }
pub use common::unescape;
fn first(s: &str, n: usize) -> String { s.chars().take(n).collect() }
fn last(s: &str, n: usize) -> &str { s.char_indices().rev().nth(n - 1).map_or(s, |(i, _)| &s[i..]) }

type Out = Result<Value, (u16, String)>;
fn no<T>(status: u16, why: &str) -> Result<T, (u16, String)> { Err((status, why.into())) }

/* ---------- chats ---------- */
static CHATS: Mutex<Vec<Value>> = Mutex::new(Vec::new());
struct Run { message: String, chat: String, stop: Stop }
static RUNNING: Mutex<Vec<Run>> = Mutex::new(Vec::new());
fn chats() -> MutexGuard<'static, Vec<Value>> { CHATS.lock().unwrap_or_else(|e| e.into_inner()) }
fn running() -> MutexGuard<'static, Vec<Run>> { RUNNING.lock().unwrap_or_else(|e| e.into_inner()) }
fn save(chats: &mut Vec<Value>) {
    let extra = chats.len().saturating_sub(40);
    chats.drain(..extra);
    let (file, tmp) = (data().join("chats.json"), data().join("chats.json.tmp"));
    let done = std::fs::write(&tmp, serde_json::to_vec(chats).unwrap()).and_then(|_| std::fs::rename(&tmp, &file));
    if let Err(e) = done { log(&format!("could not save chats: {e}")); }
}
fn find<'a>(chats: &'a mut [Value], id: &Value) -> Option<&'a mut Value> { chats.iter_mut().find(|c| id.is_string() && c["id"] == *id) }
fn messages(chat: &mut Value) -> &mut Vec<Value> {
    if !chat["messages"].is_array() { chat["messages"] = json!([]); }
    chat["messages"].as_array_mut().unwrap()
}

// chat.live = { app, id }: a window onto a chat in the desktop app. Its messages are always read from there.
fn new_chat(b: &Value) -> Out {
    let text = |k: &str| b[k].as_str().filter(|s| !s.is_empty());
    let copy = b["copy"] == true;
    let mut c = json!({ "id": common::uuid(), "cwd": null, "project": null, "branch": null, "title": null, "native": {}, "seen": {}, "messages": [] });
    if b["agyNew"] == true {
        c["live"] = json!({ "app": "agy", "id": null });
        c["project"] = "No folder".into();
    } else if let Some(id) = text("agyId") {
        let Some(a) = agy::read_chat(id) else { return no(404, "That Antigravity chat was not found.") };
        (c["project"], c["title"], c["origin"]) = (a.project.into(), a.title.into(), id.into());
        if copy { c["copy"] = "agy".into(); c["messages"] = a.messages.into(); } else { c["live"] = json!({ "app": "agy", "id": id }); }
    } else if let Some(id) = text("deskId") {
        let Some(d) = desk::read_chat(id) else { return no(404, "That Claude chat was not found.") };
        (c["project"], c["title"], c["origin"]) = ("No folder".into(), d.title.into(), id.into());
        // A copy goes on with Claude, which is told what was said so far like any other model that joins a chat.
        if copy { c["copy"] = "claude".into(); c["messages"] = d.messages.into(); } else { c["live"] = json!({ "app": "desk", "id": id }); }
    } else if let Some(id) = text("sessionId") {
        let Some(s) = sessions::read_session(id) else { return no(404, "That Claude session was not found.") };
        (c["cwd"], c["project"], c["branch"], c["title"], c["origin"]) = (s.cwd.into(), s.project.into(), s.branch.into(), s.title.into(), id.into());
        if !copy && live::live_claude().contains_key(id) { c["live"] = json!({ "app": "claude", "id": id }); }
        else {
            c["copy"] = "claude".into();
            c["native"] = json!({ "claude": { "id": id, "fork": true } });
            c["seen"] = json!({ "claude": s.messages.len() });
            c["messages"] = s.messages.into();
        }
    } else if let Some(cwd) = text("cwd") {
        let Some(p) = sessions::list_projects().into_iter().find(|p| p["cwd"] == cwd) else { return no(400, "Unknown project folder.") };
        for k in ["cwd", "project", "branch"] { c[k] = p[k].clone(); }
    }
    let out = public(&c);
    let mut all = chats();
    all.push(c);
    save(&mut all);
    Ok(json!({ "chat": out }))
}
fn public(c: &Value) -> Value {
    let mut out = Map::new();
    for k in ["copy", "id", "project", "cwd", "branch", "title", "origin"] { if let Some(v) = c.get(k) { out.insert(k.into(), v.clone()); } }
    out.insert("busy".into(), running().iter().any(|r| c["id"] == r.chat).into());
    let list = c["messages"].as_array().map_or(&[][..], Vec::as_slice);
    if c["live"].is_object() { out.insert("live".into(), live_view(c)); out.insert("messages".into(), json!([])); }
    else { out.insert("messages".into(), shown::dress_all(list[list.len().saturating_sub(60)..].to_vec(), &c["cwd"]).into()); }
    out.into()
}

// Each model keeps its own native session. Before a turn, hand it what the others said since it last spoke.
fn prompt_for(chat: &Value, app: &str, text: &str, up_to: usize) -> String {
    let seen = chat["seen"][app].as_u64().unwrap_or(0) as usize;
    let list = chat["messages"].as_array().map_or(&[][..], Vec::as_slice);
    let missed: Vec<String> = list.get(seen..up_to).unwrap_or(&[]).iter()
        .filter(|m| {
            let has_text = m["text"].as_str().is_some_and(|t| !t.is_empty());
            let has_img = m["images"].as_array().is_some_and(|a| !a.is_empty());
            (has_text || has_img || m["files"].is_array()) && m["error"].is_null() && m["app"] != app
        })
        .map(|m| {
            let who = if m["role"] == "user" { "User" } else { m["name"].as_str().or(m["app"].as_str()).unwrap_or("") };
            let mut body = first(m["text"].as_str().unwrap_or(""), 4000);
            if let Some(imgs) = m["images"].as_array() {
                for id in imgs.iter().filter_map(Value::as_str) {
                    if !body.is_empty() { body.push('\n'); }
                    body.push_str(&format!("[Attached image: {}]", images::dir().join(id).display()));
                }
            }
            for f in files::resolve(&json!({ "files": m["files"].as_array().into_iter().flatten().map(|f| &f["id"]).collect::<Vec<_>>() })).unwrap_or_default() { body.push('\n'); body.push_str(&files::mark(&f.1)); }
            format!("{who}: {body}")
        }).collect();
    if missed.is_empty() { return text.into(); }
    let log = missed[missed.len().saturating_sub(16)..].join("\n\n");
    format!("<earlier_in_this_chat>\nMessages from this shared chat that you have not seen. Other AI models take part too.\n\n{}\n</earlier_in_this_chat>\n\n{text}", last(&log, 16000))
}

fn send_message(b: &Value, c: &mut Conn) -> Result<(), (u16, String)> {
    struct Turn { app: String, message: Value, id: String, prompt: String, native: Option<(String, bool)>, stop: Stop }
    let (chat_id, up_to, cwd, project, attached, folders, turns) = {
        let mut all = chats();
        let Some(chat) = find(&mut all, &b["chat"]) else { return no(404, "That chat no longer exists. Start a new one.") };
        if chat["live"].is_object() { return no(400, "This chat is linked to a desktop app."); }
        let text = first(b["text"].as_str().unwrap_or("").trim(), 12000);
        let attached: Vec<Attached> = images::resolve_list(b)?;
        let files = files::resolve(b)?;
        if text.is_empty() && attached.is_empty() && files.is_empty() { return no(400, "Type, add a file, or say something first."); }
        let targets: Vec<&Value> = b["targets"].as_array().into_iter().flatten().filter(|t| (t["app"] == "claude" || t["app"] == "agy") && t["model"].as_str().is_some_and(is_model)).take(2).collect();
        if targets.is_empty() || (targets.len() == 2 && targets[0]["app"] == targets[1]["app"]) { return no(400, "Pick a model first."); }
        let chat_id = chat["id"].as_str().unwrap_or("").to_string();
        let mut run = running();
        if run.iter().any(|r| r.chat == chat_id) { return no(409, "Still answering. Stop it first."); }

        let up_to = messages(chat).len();
        let mut user_msg = json!({ "id": common::uuid(), "role": "user", "text": text, "at": common::now_ms() });
        if !attached.is_empty() { user_msg["images"] = json!(attached.iter().map(|i| &i.id).collect::<Vec<_>>()); }
        if !files.is_empty() { user_msg["files"] = files.iter().map(|f| f.0.clone()).collect(); }
        messages(chat).push(user_msg);
        if chat["title"].as_str().is_none_or(str::is_empty) {
            chat["title"] = if !text.is_empty() { first(&text, 80) } else if let Some(f) = files.first() { first(f.0["name"].as_str().unwrap_or("File"), 80) } else if attached.len() == 1 { "Image".into() } else { "Images".into() }.into();
        }
        let mut prompt_text = if !text.is_empty() { text.clone() } else if files.is_empty() { "Look at the attached image(s) and help with what's shown.".into() } else { "Look at what is attached and help with it.".into() };
        for f in &files { prompt_text.push_str("\n\n"); prompt_text.push_str(&files::mark(&f.1)); }
        let folders = files::folders(messages(chat));
        let mut turns = vec![];
        for t in targets {
            let (app, id, stop) = (t["app"].as_str().unwrap_or("").to_string(), common::uuid(), Stop::default());
            let name = first(t["name"].as_str().filter(|n| !n.is_empty()).or(t["model"].as_str()).unwrap_or(""), 60);
            let message = json!({ "id": id, "role": "assistant", "app": app, "model": t["model"], "name": name, "text": "", "at": common::now_ms() });
            let n = &chat["native"][&app];
            turns.push(Turn { prompt: prompt_for(chat, &app, &prompt_text, up_to), native: n["id"].as_str().map(|i| (i.into(), n["fork"] == true)), message: message.clone(), app, id: id.clone(), stop: stop.clone() });
            messages(chat).push(message);
            run.push(Run { message: id, chat: chat_id.clone(), stop });
        }
        let cwd = chat["cwd"].as_str().filter(|c| !c.is_empty()).map(PathBuf::from);
        (chat_id, up_to, cwd.clone().unwrap_or_else(blank), cwd.is_some(), attached, folders, turns)
    };

    let out = Mutex::new(c.stream("Access-Control-Allow-Origin: *\r\nContent-Type: application/x-ndjson\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\n"));
    let emit = |e: Value| { // the answer is finished and saved even if the widget went away
        let mut s = out.lock().unwrap_or_else(|e| e.into_inner());
        if s.as_mut().is_some_and(|s| common::chunk(s, format!("{e}\n").as_bytes()).is_err()) { *s = None; }
    };
    let edit = |id: &str, f: &mut dyn FnMut(&mut Value)| {
        let mut all = chats();
        if let Some(m) = find(&mut all, &chat_id.as_str().into()).and_then(|c| messages(c).iter_mut().rfind(|m| m["id"] == id)) { f(m); }
    };
    std::thread::scope(|scope| for t in &turns {
        let (emit, edit, cwd, chat_id, attached, folders) = (&emit, &edit, &cwd, &chat_id, &attached, &folders);
        scope.spawn(move || {
            emit(json!({ "type": "start", "message": t.message }));
            let mut text = String::new();
            let ask = Ask { app: &t.app, prompt: &t.prompt, model: t.message["model"].as_str().unwrap_or(""), cwd, project, native: t.native.clone(), images: attached, folders };
            let mut say = |d: &str| {
                text.push_str(d);
                edit(&t.id, &mut |m| m["text"] = text.as_str().into());
                emit(json!({ "type": "text", "id": t.id, "delta": d }));
            };
            let r = agents::ask(&ask, &t.stop, |p| match p { Part::Text(d) => say(&d), Part::Status(s) => emit(json!({ "type": "status", "id": t.id, "status": s })) });
            let (mut stopped, mut error, mut native) = (false, None, None);
            match r {
                Ok(a) => {
                    if let Some(full) = a.text.filter(|f| !f.is_empty()) { if text.is_empty() { text = full; emit(json!({ "type": "text", "id": t.id, "delta": text })); } }
                    stopped = a.stopped;
                    if !stopped && text.is_empty() { error = Some("No reply came back. Try again or pick another model.".to_string()); }
                    native = a.id;
                }
                Err(e) => error = Some(first(&e, 400)),
            }
            if let Some(id) = native {
                if let Some(c) = find(&mut chats(), &chat_id.as_str().into()) { c["native"][&t.app] = json!({ "id": id }); if error.is_none() { c["seen"][&t.app] = (up_to + 1).into(); } }
            }
            running().retain(|r| r.message != t.id);
            let mut end = t.message.clone();
            (end["text"], end["at"]) = (text.into(), common::now_ms().into());
            if stopped { end["stopped"] = true.into(); }
            if let Some(e) = error { end["error"] = e.into(); }
            edit(&t.id, &mut |m| *m = end.clone());
            emit(json!({ "type": "end", "message": shown::dress(end, &if project { json!(cwd) } else { Value::Null }) }));
        });
    });
    save(&mut chats());
    if let Some(mut s) = out.into_inner().unwrap_or_else(|e| e.into_inner()) { let _ = s.write_all(b"0\r\n\r\n"); }
    Ok(())
}

/* ---------- live chats ---------- */
fn live_view(chat: &Value) -> Value {
    let id = chat["live"]["id"].as_str().unwrap_or("");
    if chat["live"]["app"] == "agy" {
        let c = agy::read_chat(id);
        let title = c.as_ref().map_or(chat["title"].clone(), |c| c.title.as_str().into());
        return json!({ "app": "agy", "connected": live::agy_linked(), "working": c.as_ref().is_some_and(|c| c.working), "title": title, "messages": shown::dress_all(c.map_or(vec![], |c| c.messages), &Value::Null) });
    }
    if chat["live"]["app"] == "desk" { // can only be read
        let c = desk::read_chat(id);
        let title = c.as_ref().map_or(chat["title"].clone(), |c| c.title.as_str().into());
        return json!({ "app": "desk", "connected": false, "working": false, "title": title, "saved": c.as_ref().map_or("summary", |c| c.state), "messages": shown::dress_all(c.map_or(vec![], |c| c.messages), &Value::Null) });
    }
    let (s, all) = (sessions::read_session(id), live::live_claude());
    let on = all.get(id).map(|l| l.status.as_str());
    let title = s.as_ref().map_or(chat["title"].clone(), |s| s.title.as_str().into());
    json!({ "app": "claude", "connected": on.is_some(), "working": on == Some("busy"), "needsYou": on.is_some_and(|s| s != "busy" && s != "idle"), "title": title, "plan": s.as_ref().and_then(|s| s.plan.clone()), "messages": shown::dress_all(s.map_or(vec![], |s| s.messages), &Value::Null) })
}
fn find_live(b: &Value) -> Out {
    match find(&mut chats(), &b["chat"]).filter(|c| c["live"].is_object()) { Some(c) => Ok(c.clone()), None => no(404, "That chat no longer exists. Open it again.") }
}
fn send_live(b: &Value) -> Out {
    let chat = find_live(b)?;
    if chat["live"]["app"] == "desk" { return no(400, "Claude chats can only be read here. Reply in a copy, or open it in Claude."); }
    let text = first(b["text"].as_str().unwrap_or("").trim(), 12000);
    let (attached, files) = (images::resolve_list(b)?, files::resolve(b)?);
    if text.is_empty() && attached.is_empty() && files.is_empty() { return no(400, "Type, add a file, or say something first."); }
    let mut delivered = if !text.is_empty() { text } else if files.is_empty() { "Look at the attached image(s).".into() } else { "Look at the attached file(s).".into() };
    let marks: Vec<String> = attached.iter().map(|i| format!("[Attached image: {}]", i.path.display())).chain(files.iter().map(|f| files::mark(&f.1))).collect();
    if !marks.is_empty() { delivered.push_str("\n\n"); delivered.push_str(&marks.join("\n")); }
    let id = chat["live"]["id"].as_str();
    if chat["live"]["app"] == "claude" { live::send_to_claude(id.unwrap_or(""), &delivered).map_err(|e| (502, e))?; return Ok(json!({})); }
    let out = live::send_to_agy(id, &delivered).map_err(|e| (502, e))?;
    if id.is_none() {
        let new = (0..out.len()).filter_map(|i| out.get(i..i + 36)).find(|s| sessions::is_id(s) && [8, 13, 18, 23].iter().all(|i| s.as_bytes()[*i] == b'-') && s.matches('-').count() == 4);
        let Some(new) = new else { return no(502, "The chat started in Antigravity, but this widget couldn't follow it. Open it from Your chats.") };
        let mut all = chats();
        if let Some(c) = find(&mut all, &b["chat"]) { c["live"]["id"] = new.into(); c["origin"] = new.into(); }
        save(&mut all);
    }
    Ok(json!({}))
}

/* ---------- http ---------- */
fn state() -> Value {
    let newest = chats().last().cloned();
    let mut out = json!({ "claude": agents::claude_models(), "agy": agents::agy_models(), "projects": sessions::list_projects(), "voice": voice::status(), "agyLinked": live::agy_linked() });
    if let Some(c) = newest { out["chat"] = public(&c); }
    out
}
fn all_sessions() -> Value {
    let ours: HashSet<String> = chats().iter().map(|c| &c["native"]["claude"]).filter(|n| n["fork"] != true).filter_map(|n| n["id"].as_str().map(String::from)).collect();
    let linked = live::agy_linked();
    let mut list = agy::list_chats(linked);
    list.extend(desk::list_chats());
    list.extend(sessions::list_sessions(&ours, &blank()));
    list.sort_by_key(|c| -c["at"].as_i64().unwrap_or(0));
    json!({ "agyLinked": linked, "sessions": list })
}

fn serve_widget(q: &Req, c: &mut Conn, token: &str) {
    // Same widget in a normal browser tab. Other sites must not be able to load config.js and read the token.
    let site = q.header("sec-fetch-site");
    if !["", "same-origin", "none"].contains(&site) && q.header("sec-fetch-mode") != "navigate" { return c.reply(403, "", b""); }
    let safe = "Cache-Control: no-store\r\nCross-Origin-Resource-Policy: same-origin\r\nX-Frame-Options: DENY\r\nX-Content-Type-Options: nosniff\r\n";
    let name = unescape(q.path().trim_start_matches('/'));
    let name = if name.is_empty() { "index.html" } else { &name };
    let kind = match name.rsplit('.').next().unwrap_or("") { "html" => "text/html; charset=utf-8", "js" => "text/javascript; charset=utf-8", "css" => "text/css; charset=utf-8", "svg" => "image/svg+xml", "json" => "application/json", _ => "application/octet-stream" };
    let headers = format!("{safe}Content-Type: {kind}\r\n");
    if name == "scripts/config.js" { return c.reply(200, &headers, format!("window.AICHAT = {{ base: \"\", token: {} }};", json!(token)).as_bytes()); }
    // Only plain names, so nothing outside the widget's own folder can be asked for.
    let plain = name.split('/').all(|p| !p.is_empty() && !p.starts_with('.') && p.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b)));
    match plain.then(|| std::fs::read(home().join("widget").join(name)).ok()).flatten() { Some(b) => c.reply(200, &headers, &b), None => c.reply(404, "", b"") }
}

fn handle(q: &Req, c: &mut Conn, token: &str) {
    // Reject DNS rebinding: only answer to our own loopback names.
    if ![format!("127.0.0.1:{}", port()), format!("localhost:{}", port())].iter().any(|h| h == q.header("host")) { return c.reply(403, "", b""); }
    if !q.path().starts_with("/api/") { return serve_widget(q, c, token); }
    // The iCUE page has an opaque origin, so CORS is open and the token is what grants access.
    if q.method == "OPTIONS" {
        return c.reply(204, "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Headers: x-token, content-type\r\nAccess-Control-Allow-Methods: GET, POST\r\nAccess-Control-Allow-Private-Network: true\r\nAccess-Control-Max-Age: 600\r\n", b"");
    }
    let out = (|| {
        let query_tok = if q.method == "GET" && q.path().starts_with("/api/image/") {
            q.url.split_once('?').and_then(|(_, qs)| common::field(qs, "token"))
        } else { None };
        let got_tok = if !q.header("x-token").is_empty() { q.header("x-token") } else { query_tok.as_deref().unwrap_or("") };
        if !common::same(got_tok.as_bytes(), token.as_bytes()) { return no(401, "This widget is not paired with the helper. Run install again."); }
        if q.method == "GET" && q.path().starts_with("/api/image/") {
            let name = &q.path()[11..];
            return match images::read(name).or_else(|| shown::read(name)) {
                Some((mime, bytes)) => {
                    let hdr = format!("Access-Control-Allow-Origin: *\r\nCross-Origin-Resource-Policy: cross-origin\r\nContent-Type: {mime}\r\nX-Content-Type-Options: nosniff\r\nContent-Security-Policy: sandbox; default-src 'none'; style-src 'unsafe-inline'; img-src data:\r\nCache-Control: private, max-age=86400\r\n");
                    c.reply(200, &hdr, &bytes);
                    Ok(None)
                }
                None => no(404, "Image not found."),
            };
        }
        if q.method == "POST" && q.path() == "/api/image" {
            if q.too_big { return no(413, "Image is too large (max 10 MB)."); }
            return Ok(Some(images::save(&q.body)?));
        }
        if q.too_big || q.body.len() > 100_000 { return no(413, "Message is too long."); }
        let b: Value = if q.body.is_empty() { json!({}) } else { serde_json::from_slice(&q.body).map_err(|_| (400, "Bad request.".to_string()))? };
        Ok(Some(match (q.method.as_str(), &q.path()[5..]) {
            ("POST", "chat/send") => { send_message(&b, c)?; return Ok(None); }
            ("POST", "agy/next") => { live::agy_next(c); return Ok(None); }
            ("POST", "clipboard/image") => images::from_clipboard()?,
            ("POST", "clipboard/text") => images::copy_text(b["text"].as_str().unwrap_or(""))?,
            ("POST", "screen/snap") => images::snap_screen()?,
            ("POST", "files/pick") => files::pick()?,
            ("GET", "state") => state(),
            ("GET", "sessions") => all_sessions(),
            ("GET", "usage") => usage::usage(),
            ("POST", "live/view") => live_view(&find_live(&b)?),
            ("POST", "live/send") => send_live(&b)?,
            ("POST", "desk/open") => { desk::open(find_live(&b)?["live"]["id"].as_str().unwrap_or("")).map_err(|e| (502, e))?; json!({}) }
            ("POST", "agy/done") => live::agy_done(&b),
            ("POST", "chat/new") => new_chat(&b)?,
            ("POST", "chat/stop") => {
                let stops: Vec<Stop> = running().iter().filter(|r| b["chat"] == r.chat).map(|r| r.stop.clone()).collect();
                for s in stops { s.stop(); }
                json!({})
            }
            ("POST", "voice/listen") => voice::listen(),
            ("POST", "voice/finish") => voice::finish(),
            ("POST", "voice/cancel") => voice::cancel(),
            ("GET", "voice/poll") => voice::poll(),
            ("POST", "voice/speak") => voice::speak(b["text"].as_str().unwrap_or(""), b["app"].as_str().unwrap_or("")),
            ("POST", "voice/hush") => voice::hush(),
            _ => return no(404, "Not found."),
        }))
    })();
    match out {
        Ok(None) => {}
        Ok(Some(v)) => c.reply(200, JSON, v.to_string().as_bytes()),
        Err((status, why)) => c.reply(status, JSON, json!({ "error": why }).to_string().as_bytes()),
    }
}

static TOKEN: OnceLock<String> = OnceLock::new();
fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("relay-hook") => return live::relay_hook(),
        Some("link") => { common::stay_out_of_the_way(); return live::link(); }
        _ => {}
    }
    // Only one copy can hold the port, so a second one ends here.
    let Ok(listener) = std::net::TcpListener::bind(("127.0.0.1", port())) else { return };
    common::stay_out_of_the_way();
    let _ = std::fs::create_dir_all(blank());
    let file = home().join("config.json");
    let mut cfg: Value = std::fs::read(&file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or(json!({}));
    if cfg["token"].as_str().is_none_or(str::is_empty) {
        let mut b = [0u8; 24];
        common::random(&mut b);
        cfg["token"] = common::hex(&b).into();
        let _ = std::fs::write(&file, serde_json::to_vec_pretty(&cfg).unwrap());
    }
    let _ = TOKEN.set(cfg["token"].as_str().unwrap().into());
    *chats() = std::fs::read(data().join("chats.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    common::serve(listener, images::MAX_BYTES, |q, c| handle(q, c, TOKEN.get().unwrap()));
}
