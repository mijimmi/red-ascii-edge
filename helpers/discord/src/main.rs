//! Discord Helper: lets the iCUE widget talk to the Discord app on this PC.
//! Widget <-- http://127.0.0.1:47831 --> this program <-- named pipe --> Discord.
//! Reads the same config.json as the Node version it replaces. `discord-helper.exe stop` ends the running copy.
#![windows_subsystem = "windows"]
mod pipe;

use common::{go, now_ms, Conn, Req, Waited};
use pipe::{finish, Answer, Fail, Link};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

const PORT: u16 = 47831;
const SCOPES: [&str; 5] = ["identify", "rpc", "rpc.voice.read", "rpc.voice.write", "rpc.notifications.read"];
const MAX_PINGS: usize = 20;
const MAX_COUNTED: usize = 20;
const MAX_INSIDE: usize = 12;

/* ---------- settings ---------- */
struct Setup { home: PathBuf, port: u16, pipes: Vec<String>, api: String, cdn: String, retry: u64 }
static SETUP: OnceLock<Setup> = OnceLock::new();
fn setup() -> &'static Setup { SETUP.get().unwrap() }

fn read_config(home: &std::path::Path) -> Option<Value> { serde_json::from_slice(&std::fs::read(home.join("config.json")).ok()?).ok() }
fn write_config(cfg: &Value) {
    let (file, tmp) = (setup().home.join("config.json"), setup().home.join("config.json.tmp"));
    if std::fs::write(&tmp, serde_json::to_vec_pretty(cfg).unwrap()).is_ok() { let _ = std::fs::rename(tmp, file); }
}
fn clean(s: &str) -> String { s.chars().map(|c| c.to_ascii_uppercase()).filter(char::is_ascii_alphanumeric).collect() }

/* ---------- state ---------- */
struct Person { id: String, name: String, avatar: String, me: bool, muted: bool, deaf: bool, speaking: bool }
struct Call { id: String, name: String, guild_id: Option<String>, guild: String, ping: Option<i64> }
struct Guild { id: String, name: String, icon: Option<String> }
struct Room { id: String, name: String, voice: bool, count: usize, people: Value }
struct Server { id: String, name: String, rooms: Vec<Room> }
struct Ping { id: String, channel: String, guild: Option<String>, name: String, avatar: Option<String>, place: String, parts: Vec<Value>, at: bool, time: i64 }
struct Known { name: String, kind: i64, guild: Option<String> }
struct Client { id: u64, sock: TcpStream }

#[derive(Default)]
struct State {
    status: &'static str, note: String, cfg: Value, me: Value,
    mute: bool, deaf: bool,
    call: Option<Call>, people: Vec<Person>, guilds: Vec<Guild>, server: Option<Server>, pings: Vec<Ping>,
    channels: HashMap<String, Known>, subs: Vec<(&'static str, Value)>,
    link: Option<Arc<Link>>, join_run: u32, browse_run: u32,
    clients: Vec<Client>, next: u64, dirty: bool, counting: bool,
}
static STATE: OnceLock<Mutex<State>> = OnceLock::new();
static CHANGED: Condvar = Condvar::new();
fn st() -> MutexGuard<'static, State> { STATE.get().unwrap().lock().unwrap_or_else(|e| e.into_inner()) }
impl State {
    fn push(&mut self) { self.dirty = true; CHANGED.notify_one(); }
    fn set(&mut self, status: &'static str, note: &str) { self.status = status; self.note = note.into(); self.push(); }
}
fn log(what: &str) { println!("Discord: {what}"); }
fn text(v: &Value) -> Option<String> { v.as_str().map(String::from) }

fn snapshot(s: &State) -> String {
    let unread = |f: &dyn Fn(&Ping) -> bool| s.pings.iter().filter(|p| f(p)).count();
    let mut o = json!({
        "status": s.status, "note": s.note, "me": if s.me.is_null() { Value::Null } else { json!({ "id": s.me["id"], "name": name_of(&s.me), "avatar": picture(&s.me) }) },
        "mute": s.mute, "deaf": s.deaf, "call": null, "server": null,
        "guilds": s.guilds.iter().map(|g| json!({ "id": g.id, "name": g.name, "icon": g.icon, "n": unread(&|p| p.guild.as_ref() == Some(&g.id)) })).collect::<Vec<_>>(),
        "pings": s.pings.iter().map(|p| json!({ "id": p.id, "channelId": p.channel, "guildId": p.guild, "name": p.name, "avatar": p.avatar, "where": p.place, "parts": p.parts, "at": p.at, "time": p.time })).collect::<Vec<_>>(),
    });
    if let Some(c) = &s.call {
        o["call"] = json!({ "id": c.id, "name": c.name, "guildId": c.guild_id, "guild": c.guild, "ping": c.ping,
            "people": s.people.iter().map(|p| json!({ "id": p.id, "name": p.name, "avatar": p.avatar, "me": p.me, "muted": p.muted, "deaf": p.deaf, "speaking": p.speaking })).collect::<Vec<_>>() });
    }
    if let Some(v) = &s.server {
        o["server"] = json!({ "id": v.id, "name": v.name, "channels": v.rooms.iter().map(|c| json!({ "id": c.id, "name": c.name, "kind": if c.voice { "voice" } else { "text" }, "people": c.people,
            "n": unread(&|p| p.channel == c.id), "count": if s.call.as_ref().is_some_and(|x| x.id == c.id) { s.people.len() } else { c.count } })).collect::<Vec<_>>() });
    }
    let mut line = o.to_string();
    line.push('\n');
    line
}

/// Sends changes to the widgets. Asleep unless something changed or a widget is connected and due its 8-second beat.
fn pusher() {
    let (mut last, mut beat, mut recount) = (String::new(), Instant::now(), Instant::now());
    let mut s = st();
    loop {
        while !s.dirty {
            if s.clients.is_empty() { s = CHANGED.wait(s).unwrap_or_else(|e| e.into_inner()); continue; }
            let due = Duration::from_secs(8).saturating_sub(beat.elapsed()).min(Duration::from_secs(15).saturating_sub(recount.elapsed()));
            if due.is_zero() { break; }
            s = CHANGED.wait_timeout(s, due).unwrap_or_else(|e| e.into_inner()).0;
        }
        if s.dirty {
            drop(s);
            std::thread::sleep(Duration::from_millis(25)); // changes come in bursts
            s = st();
            s.dirty = false;
            if !s.clients.is_empty() {
                let line = snapshot(&s);
                if line != last { s.clients.retain_mut(|c| common::chunk(&mut c.sock, line.as_bytes()).is_ok()); last = line; }
            }
        }
        if beat.elapsed() >= Duration::from_secs(8) { beat = Instant::now(); s.clients.retain_mut(|c| common::chunk(&mut c.sock, b"\n").is_ok()); }
        if recount.elapsed() >= Duration::from_secs(15) {
            recount = Instant::now();
            if !s.clients.is_empty() && s.status == "ready" { let run = s.browse_run; go(move || count(run)); }
        }
    }
}

/* ---------- people and pictures ---------- */
fn picture(u: &Value) -> String {
    let (id, cdn) = (u["id"].as_str().unwrap_or(""), &setup().cdn);
    match u["avatar"].as_str().filter(|a| !a.is_empty()) {
        Some(a) => format!("{cdn}/avatars/{id}/{a}.png?size=256"),
        None => format!("{cdn}/embed/avatars/{}.png", id.parse::<u64>().map_or(0, |n| (n >> 22) % 6)),
    }
}
fn name_of(u: &Value) -> String {
    [&u["global_name"], &u["username"]].iter().find_map(|v| v.as_str().filter(|s| !s.is_empty())).unwrap_or("Someone").into()
}
fn nick_of(vs: &Value) -> String { vs["nick"].as_str().filter(|s| !s.is_empty()).map_or_else(|| name_of(&vs["user"]), String::from) }
impl State {
    fn put_person(&mut self, vs: &Value) {
        let (u, v) = (&vs["user"], &vs["voice_state"]);
        let Some(id) = text(&u["id"]) else { return };
        let on = |k: &str| v[k].as_bool().unwrap_or(false);
        let at = self.people.iter().position(|p| p.id == id);
        let p = Person { name: nick_of(vs), avatar: picture(u), me: self.me["id"] == id, muted: on("mute") || on("self_mute") || on("suppress"), deaf: on("deaf") || on("self_deaf"),
            speaking: at.is_some_and(|i| self.people[i].speaking), id };
        match at { Some(i) => self.people[i] = p, None => self.people.push(p) }
    }
    fn voice(&mut self, v: &Value) {
        if let Some(b) = v["mute"].as_bool() { self.mute = b; }
        if let Some(b) = v["deaf"].as_bool() { self.deaf = b; }
        self.push();
    }
}

/* ---------- signing in: PKCE, so there is no client secret to store ---------- */
struct Refused { message: String, refused: bool }
fn token(pairs: &[(&str, &str)]) -> Result<(), Refused> {
    let id = text(&st().cfg["clientId"]).unwrap_or_default();
    let mut all = vec![("client_id", id.as_str())];
    all.extend_from_slice(pairs);
    let (status, body) = common::post_form(&format!("{}/oauth2/token", setup().api), &common::form(&all)).map_err(|message| Refused { message, refused: false })?;
    let out: Value = serde_json::from_slice(&body).unwrap_or(Value::Null);
    let access = out["access_token"].as_str().unwrap_or("");
    if !(200..300).contains(&status) || access.is_empty() {
        let message = text(&out["error_description"]).or(text(&out["error"])).unwrap_or(format!("Discord sign-in failed ({status})."));
        return Err(Refused { message, refused: (400..500).contains(&status) });
    }
    let mut s = st();
    s.cfg["tokens"] = json!({ "access": access, "refresh": out["refresh_token"], "expires": now_ms() + out["expires_in"].as_i64().unwrap_or(0) * 1000 });
    write_config(&s.cfg);
    Ok(())
}
fn forget_tokens() {
    let mut s = st();
    if let Some(o) = s.cfg.as_object_mut() { o.remove("tokens"); }
    write_config(&s.cfg);
}
fn b64url(b: &[u8]) -> String {
    const A: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    b.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        (0..=c.len()).map(move |i| A[(n >> (18 - 6 * i) & 63) as usize] as char)
    }).collect()
}
fn authorize() {
    let link = {
        let mut s = st();
        let Some(l) = s.link.clone().filter(|_| s.status == "connect") else { return };
        s.set("waiting", "");
        l
    };
    let mut seed = [0u8; 48];
    common::random(&mut seed);
    let verifier = b64url(&seed);
    let id = st().cfg["clientId"].clone();
    let done = link.call_for("AUTHORIZE", json!({ "client_id": id, "scopes": SCOPES, "code_challenge": b64url(&Sha256::digest(verifier.as_bytes())), "code_challenge_method": "S256" }), 180)
        .map_err(|e| e.message)
        .and_then(|a| {
            let code = a["code"].as_str().unwrap_or("");
            let body = [("grant_type", "authorization_code"), ("code", code), ("code_verifier", &verifier), ("redirect_uri", "http://localhost")];
            // Discord's page does not say whether this flow needs the redirect address, so send the registered one if asked.
            token(&body[..3]).or_else(|e| if e.message.to_lowercase().contains("redirect") { token(&body) } else { Err(e) }).map_err(|e| e.message)
        });
    match done {
        Ok(()) => authenticate(&link),
        Err(e) => { let mut s = st(); if is_current(&s, &link) { s.set("connect", &e); } }
    }
}
fn is_current(s: &State, link: &Arc<Link>) -> bool { s.link.as_ref().is_some_and(|l| Arc::ptr_eq(l, link)) }

fn authenticate(link: &Arc<Link>) {
    let expires = || st().cfg["tokens"]["expires"].as_f64();
    if expires().is_some_and(|e| e < now_ms() as f64 + 3600e3) {
        let refresh = text(&st().cfg["tokens"]["refresh"]).unwrap_or_default();
        // Refused for good: ask the user to connect again. Offline: keep the tokens and try the old one.
        if let Err(e) = token(&[("grant_type", "refresh_token"), ("refresh_token", &refresh)]) {
            if e.refused && expires().is_some_and(|e| e < now_ms() as f64) { forget_tokens(); }
        }
    }
    let Some(access) = text(&st().cfg["tokens"]["access"]) else { return st().set("connect", "") };
    match link.call("AUTHENTICATE", json!({ "access_token": access })) {
        Ok(mut a) => { st().me = a["user"].take(); ready(link); }
        Err(e) => {
            if !is_current(&st(), link) { return; }
            if e.code.is_some() { forget_tokens(); } // only when Discord itself said no
            st().set("connect", &e.message);
        }
    }
}

/* ---------- loading what the widget shows ---------- */
fn soft(a: Answer) -> Option<Value> { a.map_err(|e| log(&e.message)).ok() }
fn ready(link: &Arc<Link>) {
    st().set("ready", "");
    let asked: Vec<_> = ["VOICE_SETTINGS_UPDATE", "VOICE_CHANNEL_SELECT", "VOICE_CONNECTION_STATUS", "NOTIFICATION_CREATE"].iter().map(|e| link.send("SUBSCRIBE", json!({}), Some(e))).collect();
    for a in asked { soft(finish(a, 10)); }
    if let Some(v) = soft(link.call("GET_VOICE_SETTINGS", json!({}))) { st().voice(&v); }
    if let Some(v) = soft(link.call("GET_GUILDS", json!({}))) {
        let mut s = st();
        s.guilds = v["guilds"].as_array().into_iter().flatten().filter_map(|g| Some(Guild { id: text(&g["id"])?, name: text(&g["name"]).unwrap_or_default(), icon: text(&g["icon_url"]) })).collect();
        s.push();
    }
    if let Some(c) = soft(link.call("GET_SELECTED_VOICE_CHANNEL", json!({}))) { enter(link, text(&c["id"])); }
    let first = {
        let s = st();
        let here = s.call.as_ref().and_then(|c| c.guild_id.clone()).filter(|g| s.guilds.iter().any(|x| x.id == *g));
        here.or_else(|| s.guilds.first().map(|g| g.id.clone())).filter(|_| s.server.is_none())
    };
    if let Some(g) = first { if let Err(e) = browse(link, &g) { log(&e.message); } }
    let bare: Vec<String> = st().guilds.iter().filter(|g| g.icon.is_none()).map(|g| g.id.clone()).collect();
    for id in bare {
        let Ok(full) = link.call("GET_GUILD", json!({ "guild_id": id })) else { continue };
        let mut s = st();
        if let (Some(url), Some(g)) = (text(&full["icon_url"]), s.guilds.iter_mut().find(|g| g.id == id)) { g.icon = Some(url); s.push(); }
    }
}

fn channel(link: &Link, id: &str) -> Answer {
    let c = link.call("GET_CHANNEL", json!({ "channel_id": id }))?;
    let mut s = st();
    if s.channels.len() > 500 { s.channels.clear(); }
    s.channels.insert(id.into(), Known { name: text(&c["name"]).unwrap_or_default(), kind: c["type"].as_i64().unwrap_or(-1), guild: text(&c["guild_id"]) });
    drop(s);
    Ok(c)
}

fn enter(link: &Arc<Link>, id: Option<String>) {
    let run = {
        let mut s = st();
        s.join_run += 1;
        s.people.clear();
        let old = std::mem::take(&mut s.subs);
        let run = s.join_run;
        if id.is_none() { s.call = None; s.push(); }
        drop(s);
        for (evt, args) in old { link.send("UNSUBSCRIBE", args, Some(evt)); }
        run
    };
    let Some(id) = id else { return };
    let args = json!({ "channel_id": id });
    for evt in ["VOICE_STATE_CREATE", "VOICE_STATE_UPDATE", "VOICE_STATE_DELETE", "SPEAKING_START", "SPEAKING_STOP"] {
        { let mut s = st(); if s.join_run != run { return; } s.subs.push((evt, args.clone())); }
        link.send("SUBSCRIBE", args.clone(), Some(evt));
    }
    let Some(c) = soft(channel(link, &id)) else { return };
    let mut s = st();
    if run != s.join_run { return; }
    for vs in c["voice_states"].as_array().into_iter().flatten() { s.put_person(vs); }
    let guild_id = text(&c["guild_id"]);
    let guild = s.guilds.iter().find(|g| Some(&g.id) == guild_id.as_ref()).map_or(String::new(), |g| g.name.clone());
    s.call = Some(Call { id, name: text(&c["name"]).filter(|n| !n.is_empty()).unwrap_or("Direct call".into()), guild_id, guild, ping: None });
    s.push();
}

fn browse(link: &Link, id: &str) -> Result<(), Fail> {
    let (run, name) = {
        let mut s = st();
        s.browse_run += 1;
        let Some(g) = s.guilds.iter().find(|g| g.id == id) else { return Err("That server is gone.".into()) };
        (s.browse_run, g.name.clone())
    };
    let list = link.call("GET_CHANNELS", json!({ "guild_id": id }))?;
    let kind = |types: [i64; 2], voice| list["channels"].as_array().into_iter().flatten().filter(move |c| c["type"].as_i64().is_some_and(|t| types.contains(&t)))
        .filter_map(move |c| Some(Room { id: text(&c["id"])?, name: text(&c["name"]).unwrap_or_default(), voice, count: 0, people: json!([]) }));
    {
        let mut s = st();
        if run != s.browse_run { return Ok(()); }
        s.server = Some(Server { id: id.into(), name, rooms: kind([2, 13], true).chain(kind([0, 5], false)).collect() });
        s.push();
    }
    count(run);
    Ok(())
}
/// Who is in each voice channel of the server on screen.
fn count(run: u32) {
    let (link, rooms) = {
        let mut s = st();
        if s.counting || run != s.browse_run { return; }
        let Some(link) = s.link.clone() else { return };
        s.counting = true;
        (link, s.server.iter().flat_map(|v| &v.rooms).filter(|c| c.voice).take(MAX_COUNTED).map(|c| c.id.clone()).collect::<Vec<_>>())
    };
    for id in rooms {
        let full = link.call("GET_CHANNEL", json!({ "channel_id": id })).unwrap_or(Value::Null);
        let inside: Vec<&Value> = full["voice_states"].as_array().into_iter().flatten().filter(|v| v["user"].is_object()).collect();
        let who: Value = inside.iter().take(MAX_INSIDE).map(|v| json!({ "id": v["user"]["id"], "name": nick_of(v), "avatar": picture(&v["user"]) })).collect();
        let mut s = st();
        if run != s.browse_run || !is_current(&s, &link) { break; }
        if let Some(c) = s.server.as_mut().and_then(|v| v.rooms.iter_mut().find(|c| c.id == id)) {
            if c.count != inside.len() || c.people != who { c.count = inside.len(); c.people = who; s.push(); }
        }
    }
    let again = { let mut s = st(); s.counting = false; s.browse_run };
    if again != run { count(again); } // another server was picked meanwhile
}

/* ---------- pings ---------- */
/// Turns <@123>, <#123> and <:emoji:123> into words, marking mentions of the user.
fn words(s: &State, content: &str, mentions: &Value) -> Vec<Value> {
    let (mut parts, mut plain, mut rest) = (vec![], String::new(), content);
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    while let Some(c) = rest.chars().next() {
        let tag = rest.strip_prefix('<').and_then(|r| r.split_once('>')).map(|(t, _)| t).unwrap_or("");
        let found: Option<(usize, String, bool)> = if let Some(id) = tag.strip_prefix("@&").filter(|t| digits(t)) {
            Some((id.len() + 4, "@role".into(), false))
        } else if let Some(id) = tag.strip_prefix("@!").or(tag.strip_prefix('@')).filter(|t| digits(t)) {
            let mine = s.me["id"] == id;
            let who = if mine { name_of(&s.me) } else { mentions.as_array().into_iter().flatten().find(|u| u["id"] == id).map_or("Someone".into(), name_of) };
            Some((tag.len() + 2, format!("@{who}"), mine))
        } else if let Some(id) = tag.strip_prefix('#').filter(|t| digits(t)) {
            Some((tag.len() + 2, format!("#{}", s.channels.get(id).map(|c| c.name.as_str()).filter(|n| !n.is_empty()).unwrap_or("channel")), false))
        } else if let Some((name, id)) = tag.strip_prefix("a:").or(tag.strip_prefix(':')).and_then(|t| t.split_once(':')) {
            (digits(id) && !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')).then(|| (tag.len() + 2, format!(":{name}:"), false))
        } else { ["@everyone", "@here"].iter().find(|w| rest.starts_with(**w)).map(|w| (w.len(), w.to_string(), true)) };
        match found {
            Some((len, t, me)) => {
                if !plain.is_empty() { parts.push(json!({ "t": std::mem::take(&mut plain) })); }
                parts.push(if me { json!({ "t": t, "me": true }) } else { json!({ "t": t }) });
                rest = &rest[len..];
            }
            None => { plain.push(c); rest = &rest[c.len_utf8()..]; }
        }
    }
    if !plain.is_empty() { parts.push(json!({ "t": plain })); }
    parts
}
fn ping(link: &Link, d: Value) {
    let (Some(id), m) = (text(&d["channel_id"]), &d["message"]) else { return };
    if !st().channels.contains_key(&id) { let _ = channel(link, &id); }
    let author = m["author"].is_object().then_some(&m["author"]);
    let mut s = st();
    let parts = match m["content"].as_str().filter(|c| !c.is_empty()) {
        Some(c) => words(&s, c, &m["mentions"]),
        None => vec![json!({ "t": d["body"].as_str().filter(|b| !b.is_empty()).unwrap_or("Sent an attachment") })],
    };
    let (place, guild) = s.channels.get(&id).map_or((String::new(), None), |c| (match c.kind {
        1 => "Direct message".into(), 3 => if c.name.is_empty() { "Group chat".into() } else { c.name.clone() }, _ => format!("#{}", c.name) }, c.guild.clone()));
    let p = Ping { id: text(&m["id"]).unwrap_or_else(common::uuid), channel: id, guild, place, at: parts.iter().any(|p| p["me"] == true), parts,
        name: author.map(name_of).or(text(&d["title"]).filter(|t| !t.is_empty())).unwrap_or("Discord".into()), avatar: author.map(picture),
        time: m["timestamp"].as_str().and_then(common::parse_iso).unwrap_or_else(now_ms) };
    s.pings.insert(0, p);
    s.pings.truncate(MAX_PINGS);
    s.push();
}

/* ---------- events and connecting ---------- */
fn on_event(link: &Arc<Link>, evt: &str, d: Value) {
    let l = link.clone();
    let mut s = st();
    match evt {
        "READY" => go(move || authenticate(&l)),
        "VOICE_CHANNEL_SELECT" => go(move || enter(&l, text(&d["channel_id"]))),
        "NOTIFICATION_CREATE" => go(move || ping(&l, d)),
        "VOICE_SETTINGS_UPDATE" => s.voice(&d),
        "VOICE_CONNECTION_STATUS" => {
            let ms = d["last_ping"].as_f64().or(d["average_ping"].as_f64());
            if let (Some(ms), Some(c)) = (ms, s.call.as_mut()) { c.ping = Some(ms.round() as i64); s.push(); }
        }
        "VOICE_STATE_CREATE" | "VOICE_STATE_UPDATE" => { s.put_person(&d); s.push(); }
        "VOICE_STATE_DELETE" => { s.people.retain(|p| d["user"]["id"] != p.id); s.push(); }
        "SPEAKING_START" | "SPEAKING_STOP" => if let Some(p) = s.people.iter_mut().find(|p| d["user_id"] == p.id) { p.speaking = evt == "SPEAKING_START"; s.push(); },
        _ => {}
    }
}
fn connect_forever() {
    loop {
        let mut wait = setup().retry;
        if let Some(link) = Link::open(&setup().pipes).map(Arc::new) {
            let hello = { let mut s = st(); s.link = Some(link.clone()); json!({ "v": 1, "client_id": s.cfg["clientId"] }) };
            link.write(0, &hello);
            let reason = link.read(|evt, d| on_event(&link, evt, d));
            let bad = reason.is_some_and(|r| r["code"] == 4000);
            let mut s = st();
            s.link = None; s.join_run += 1; s.browse_run += 1; s.me = Value::Null; s.call = None; s.server = None;
            s.subs.clear(); s.people.clear(); s.channels.clear(); s.guilds.clear();
            if bad { wait *= 6; s.set("error", "Discord does not know this Application ID. Run setup again."); } else { s.set("closed", ""); }
        }
        std::thread::sleep(Duration::from_millis(wait));
    }
}

/* ---------- what the widget may ask for ---------- */
fn act(b: &Value) -> Option<Result<(), Fail>> {
    let id = |k: &str| b[k].as_str().filter(|v| (1..=25).contains(&v.len()) && v.bytes().all(|c| c.is_ascii_digit())).map(String::from).ok_or(Fail::from("Bad id."));
    let kind = b["type"].as_str()?;
    if !["connect", "mute", "deafen", "leave", "join", "open", "browse", "clear"].contains(&kind) { return None; }
    let Some(link) = st().link.clone() else { return Some(Err("Discord is not open.".into())) };
    let set_voice = |v: Value| link.call("SET_VOICE_SETTINGS", v).map(|v| st().voice(&v));
    Some((|| match kind {
        "connect" => { go(authorize); Ok(()) }
        "mute" => { let next = { let s = st(); if s.deaf { json!({ "deaf": false, "mute": false }) } else { json!({ "mute": !s.mute }) } }; set_voice(next) }
        "deafen" => { let next = json!({ "deaf": !st().deaf }); set_voice(next) }
        "leave" => link.call("SELECT_VOICE_CHANNEL", json!({ "channel_id": null })).map(drop),
        // "force" moves the user out of the call they are in, so the widget asks them before sending it.
        "join" => {
            let mut a = json!({ "channel_id": id("channel")? });
            if b["force"] == true { a["force"] = true.into(); }
            link.call_for("SELECT_VOICE_CHANNEL", a, 20).map(drop)
        }
        "open" => {
            let c = id("channel")?;
            link.call("SELECT_TEXT_CHANNEL", json!({ "channel_id": c }))?;
            let mut s = st(); s.pings.retain(|p| p.channel != c); s.push();
            Ok(())
        }
        "browse" => browse(&link, &id("guild")?),
        _ => { let mut s = st(); s.pings.clear(); s.push(); Ok(()) } // clear
    })())
}

/* ---------- local web server ---------- */
const OPEN: &str = "Access-Control-Allow-Origin: *\r\n";
fn handle(q: &Req, c: &mut Conn, secret: &[u8], port: u16) {
    // The Host check stops a web page from reaching this server through a renamed address.
    if ![format!("localhost:{port}"), format!("127.0.0.1:{port}")].iter().any(|h| h == q.header("host")) { return c.reply(403, "", b""); }
    if q.method == "OPTIONS" {
        return c.reply(204, &format!("{OPEN}Access-Control-Allow-Headers: Authorization, Content-Type\r\nAccess-Control-Allow-Methods: GET, POST\r\nAccess-Control-Allow-Private-Network: true\r\nAccess-Control-Max-Age: 600\r\n"), b"");
    }
    let code = q.header("authorization");
    let code = if code.get(..7).is_some_and(|p| p.eq_ignore_ascii_case("bearer ")) { &code[7..] } else { code };
    if !common::same(secret, &Sha256::digest(clean(code))) { return c.reply(401, OPEN, b""); }
    if q.method == "GET" && q.url == "/events" { return events(c); }
    if q.method != "POST" { return c.reply(404, OPEN, b""); }
    if q.url == "/quit" { c.reply(200, OPEN, b"{\"ok\":true}"); std::process::exit(0); }
    if q.url != "/action" { return c.reply(404, OPEN, b""); }
    if q.too_big { return c.reply(413, OPEN, b""); }
    let out = match serde_json::from_slice::<Value>(&q.body).map(|b| act(&b)) {
        Ok(None) => return c.reply(400, OPEN, b""),
        Ok(Some(Ok(()))) => json!({ "ok": true }),
        Ok(Some(Err(e))) => { let mut m = Map::new(); m.insert("ok".into(), false.into()); m.insert("error".into(), e.message.into()); if let Some(c) = e.code { m.insert("code".into(), c.into()); } Value::Object(m) }
        Err(e) => json!({ "ok": false, "error": e.to_string() }),
    };
    c.reply(200, &format!("{OPEN}Content-Type: application/json\r\n"), out.to_string().as_bytes());
}
fn events(c: &mut Conn) {
    let Some(mut sock) = c.stream(&format!("{OPEN}Content-Type: application/x-ndjson\r\nCache-Control: no-store\r\n")) else { return };
    let mine = {
        let mut s = st();
        if common::chunk(&mut sock, snapshot(&s).as_bytes()).is_err() { return; }
        s.next += 1;
        let id = s.next;
        s.clients.push(Client { id, sock });
        CHANGED.notify_one();
        id
    };
    while c.wait(None) == Waited::Data { let mut b = [0u8; 256]; if std::io::Read::read(&mut c.sock, &mut b).is_err() { break; } }
    st().clients.retain(|x| x.id != mine);
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let home = PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join(".discord-helper");
    let mut set = Setup { home, port: PORT, pipes: (0..10).map(|i| format!(r"\\.\pipe\discord-ipc-{i}")).collect(), api: "https://discord.com/api".into(), cdn: "https://cdn.discordapp.com".into(), retry: 5000 };
    if let Some(t) = args.iter().position(|a| a == "--test").and_then(|i| serde_json::from_str::<Value>(args.get(i + 1)?).ok()) { // used by the tests only
        set = Setup { home: t["home"].as_str().unwrap().into(), port: 0, pipes: t["pipes"].as_array().unwrap().iter().filter_map(text).collect(), api: text(&t["api"]).unwrap(), cdn: text(&t["cdn"]).unwrap(), retry: t["retry"].as_u64().unwrap() };
    }
    let cfg = read_config(&set.home);
    let code = cfg.as_ref().and_then(|c| text(&c["pairingCode"])).unwrap_or_default();
    if args.get(1).is_some_and(|a| a == "stop") {
        if let Ok(mut s) = TcpStream::connect(("127.0.0.1", PORT)) {
            let _ = write!(s, "POST /quit HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nAuthorization: Bearer {code}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
            let _ = std::io::copy(&mut s, &mut std::io::sink());
        }
        return;
    }
    let Some(cfg) = cfg.filter(|c| !code.is_empty() && c["clientId"].is_string()) else { eprintln!("Run setup first."); std::process::exit(1) };
    // Only one copy can hold the port, so a second one ends here.
    let Ok(listener) = TcpListener::bind(("127.0.0.1", set.port)) else { eprintln!("Discord Helper is already running."); std::process::exit(1) };
    let port = listener.local_addr().unwrap().port();
    common::stay_out_of_the_way();
    let _ = SETUP.set(set);
    let _ = STATE.set(Mutex::new(State { status: "closed", cfg, ..Default::default() }));
    println!("port {port}");
    let _ = std::io::stdout().flush();
    go(pusher);
    go(connect_forever);
    let secret = Sha256::digest(clean(&code));
    common::serve(listener, 4096, move |q, c| handle(q, c, &secret, port));
}
