//! Spotify library: sign-in (PKCE, the listener's own Client ID), playlists, search and starting playback.
//! Reads go through Spotify's Web API. Playing goes through Spotifast's own command when it is running.
use crate::log;
use common::{base64, encode, field, request};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::os::windows::process::CommandExt;
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

pub struct Fail { status: u32, pub text: String }
type Res<T> = Result<T, Fail>;
fn fail<T>(status: u32, text: &str) -> Res<T> { Err(Fail { status, text: text.into() }) }

const SCOPES: &str = "playlist-read-private playlist-read-collaborative user-library-read user-read-recently-played user-read-playback-state user-modify-playback-state";
struct Pending { id: String, state: String, verifier: String }
#[derive(Default)]
struct Login { client: String, refresh: String, access: String, until: Option<Instant>, user: Option<String>, pending: Option<Pending> }
static LOGIN: Mutex<Option<Login>> = Mutex::new(None);
static BLOCKED: Mutex<Option<Instant>> = Mutex::new(None); // Spotify asked for a break until then
static PAGES: Mutex<Option<HashMap<String, (Instant, String)>>> = Mutex::new(None); // finished answers, which are far smaller than Spotify's own
static COVERS: Mutex<Option<HashMap<String, (&'static str, Vec<u8>)>>> = Mutex::new(None); // small playlist cover thumbnails
static NONCE: OnceLock<String> = OnceLock::new(); // proves a form post came from our own setup page
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> { m.lock().unwrap_or_else(|e| e.into_inner()) }

fn random(n: usize) -> String { let mut b = vec![0; n]; common::random(&mut b); base64(&b, true) }
pub fn nonce() -> &'static str { NONCE.get_or_init(|| random(24)) }
fn accounts() -> String { crate::FAKE.get().cloned().unwrap_or_else(|| "https://accounts.spotify.com".into()) }
fn api() -> String { crate::FAKE.get().map_or_else(|| "https://api.spotify.com/v1".into(), |f| format!("{f}/v1")) }
fn redirect() -> String { format!("http://127.0.0.1:{}/callback", crate::port()) }

/* ---------- the saved sign-in, encrypted for this Windows account only ---------- */
fn store() -> PathBuf { std::env::current_exe().unwrap_or_default().with_file_name("spotify.dat") }
fn crypt(data: &[u8], hide: bool) -> Option<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let from = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut _ };
    let mut to = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    unsafe {
        let ok = if hide { CryptProtectData(&from, null(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to) } else { CryptUnprotectData(&from, null_mut(), null(), null(), null(), CRYPTPROTECT_UI_FORBIDDEN, &mut to) };
        if ok == 0 { return None; }
        let out = std::slice::from_raw_parts(to.pbData, to.cbData as usize).to_vec();
        LocalFree(to.pbData as _);
        Some(out)
    }
}
impl Login {
    fn load() -> Login {
        let mut l = Login::default();
        let Ok(b) = std::fs::read(store()) else { return l };
        match crypt(&b, false).and_then(|b| String::from_utf8(b).ok()) {
            Some(s) => { let mut p = s.split('\n').map(String::from); l.client = p.next().unwrap_or_default(); l.refresh = p.next().unwrap_or_default(); }
            None => log("spotify store: could not be read"),
        }
        l
    }
    fn save(&self) {
        let r = crypt(format!("{}\n{}", self.client, self.refresh).as_bytes(), true).ok_or("could not encrypt".to_string()).and_then(|b| std::fs::write(store(), b).map_err(|e| e.to_string()));
        if let Err(e) = r { log(&format!("spotify store: {e}")); }
    }
    fn token(&mut self, form: &str) -> Res<()> {
        let b = http("POST", &format!("{}/api/token", accounts()), "Content-Type: application/x-www-form-urlencoded", form.as_bytes())?;
        let t: Value = serde_json::from_slice(&b).unwrap_or(Value::Null);
        let Some(a) = t["access_token"].as_str() else { return fail(0, "Spotify's answer made no sense.") };
        self.access = a.into();
        self.until = Some(Instant::now() + Duration::from_secs(t["expires_in"].as_u64().unwrap_or(3600).saturating_sub(60)));
        if let Some(r) = t["refresh_token"].as_str() { self.refresh = r.into(); }
        Ok(())
    }
}
fn login<R>(f: impl FnOnce(&mut Login) -> R) -> R { f(lock(&LOGIN).get_or_insert_with(Login::load)) }
fn forget_pages() { *lock(&PAGES) = None; }

pub fn begin(id: &str) -> Option<String> {
    use sha2::Digest;
    if id.len() != 32 || !id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) { return None; }
    let p = Pending { id: id.into(), state: random(16), verifier: random(48) };
    let url = format!("{}/authorize?response_type=code&client_id={id}&redirect_uri={}&scope={}&state={}&code_challenge_method=S256&code_challenge={}",
        accounts(), encode(&redirect()), encode(SCOPES), p.state, base64(&sha2::Sha256::digest(p.verifier.as_bytes()), true));
    login(|l| l.pending = Some(p));
    Some(url)
}
pub fn finish(code: &str, state: &str) -> Res<()> {
    login(|l| {
        if code.is_empty() || l.pending.as_ref().is_none_or(|p| p.state != state) { return fail(400, "That sign-in link is old. Start again from the Connect page."); }
        let p = l.pending.take().unwrap();
        l.token(&common::form(&[("grant_type", "authorization_code"), ("code", code), ("redirect_uri", &redirect()), ("client_id", &p.id), ("code_verifier", &p.verifier)]))?;
        (l.client, l.user) = (p.id, None);
        forget_pages();
        l.save();
        Ok(())
    })
}
pub fn disconnect() { login(|l| { l.refresh.clear(); l.access.clear(); l.user = None; forget_pages(); let _ = std::fs::remove_file(store()); }) }

/* ---------- asking Spotify ---------- */
fn http(method: &str, url: &str, headers: &str, body: &[u8]) -> Res<Vec<u8>> {
    let Ok(a) = request(method, url, headers, body) else { return fail(0, "Can't reach Spotify. Check your internet connection.") };
    if (200..400).contains(&a.status) { return Ok(a.body); }
    let text = String::from_utf8_lossy(&a.body).into_owned();
    let path = url.split('?').next().unwrap_or("").splitn(4, '/').nth(3).unwrap_or("");
    log(&format!("spotify {} {method} /{path} {}", a.status, text.chars().take(200).collect::<String>()));
    if a.status == 429 { *lock(&BLOCKED) = Some(Instant::now() + Duration::from_secs(a.retry_after.clamp(5, 3600) as u64)); }
    Err(Fail { status: a.status, text })
}
fn bearer() -> Res<String> {
    login(|l| {
        if l.refresh.is_empty() { return fail(401, "login"); }
        if l.until.is_some_and(|t| Instant::now() < t) { return Ok(l.access.clone()); }
        let old = l.refresh.clone();
        if let Err(e) = l.token(&common::form(&[("grant_type", "refresh_token"), ("refresh_token", &old), ("client_id", &l.client.clone())])) {
            if e.status != 400 { return Err(e); }
            l.refresh.clear(); // access was withdrawn
            l.access.clear();
            return fail(401, "login");
        }
        if l.refresh != old { l.save(); }
        Ok(l.access.clone())
    })
}
fn call(method: &str, path: &str, body: Option<Value>) -> Res<Value> {
    if lock(&BLOCKED).is_some_and(|t| Instant::now() < t) { return fail(429, ""); }
    let headers = format!("Authorization: Bearer {}{}", bearer()?, if body.is_some() { "\r\nContent-Type: application/json" } else { "" });
    let r = http(method, &format!("{}{path}", api()), &headers, body.map(|b| b.to_string()).unwrap_or_default().as_bytes());
    if r.as_ref().is_err_and(|e| e.status == 401) { login(|l| l.until = None); }
    Ok(serde_json::from_slice(&r?).unwrap_or(Value::Null))
}

/* ---------- lists ---------- */
fn s<'a>(v: &'a Value, path: &str) -> &'a str { v.pointer(path).and_then(Value::as_str).unwrap_or("") }
fn l<'a>(v: &'a Value, path: &str) -> impl Iterator<Item = &'a Value> { v.pointer(path).and_then(Value::as_array).into_iter().flatten().filter(|x| !x.is_null()) }
fn row(kind: &str, o: &Value, sub: String, open: bool) -> Value {
    let name = s(o, "/name");
    json!({ "kind": kind, "uri": s(o, "/uri"), "title": if name.is_empty() { format!("Untitled {kind}") } else { name.into() }, "sub": sub, "open": open })
}
fn pick_image_at<'a>(o: &'a Value, path: &str) -> &'a str {
    let imgs: Vec<&Value> = l(o, path).filter(|i| !s(i, "/url").is_empty()).collect();
    if imgs.is_empty() { return ""; }
    // Prefer a compact thumbnail (~160-320px) so transfers stay tiny while remaining sharp at 84x84.
    let best = imgs.iter().copied()
        .filter(|i| i["width"].as_u64().is_some_and(|w| (100..=360).contains(&w)))
        .min_by_key(|i| i["width"].as_u64().unwrap_or(9999))
        .or_else(|| imgs.iter().copied().min_by_key(|i| i["width"].as_u64().unwrap_or(9999)))
        .or_else(|| imgs.first().copied());
    best.map_or("", |i| s(i, "/url"))
}
fn pick_image(o: &Value) -> &str { pick_image_at(o, "/images") }
fn with_img(mut v: Value, img: &str) -> Value {
    if !img.is_empty() { v["img"] = Value::String(img.into()); }
    v
}
fn names(o: &Value) -> String { l(o, "/artists").map(|a| s(a, "/name")).collect::<Vec<_>>().join(", ") }
fn track(t: &Value) -> Value { with_img(row("track", t, names(t), false), pick_image_at(t, "/album/images")) }
fn album(a: &Value) -> Value { with_img(row("album", a, names(a), true), pick_image(a)) }
fn artist(a: &Value) -> Value { with_img(row("artist", a, "Artist".into(), false), pick_image(a)) }
fn me() -> Res<String> {
    if let Some(u) = login(|l| l.user.clone()) { return Ok(u); }
    let u = s(&call("GET", "/me", None)?, "/id").to_string();
    login(|l| l.user = Some(u.clone()));
    Ok(u)
}
fn playlist(p: &Value, me: &str) -> Value {
    let total = p.pointer("/items/total").or(p.pointer("/tracks/total")).filter(|t| !t.is_null()); // renamed in February 2026
    // Spotify only hands over the songs of playlists you own or edit; the rest can still be played.
    let mine = s(p, "/owner/id") == me || p["collaborative"] == true;
    with_img(row("playlist", p, format!("{}{}", s(p, "/owner/display_name"), total.map_or(String::new(), |t| format!("  {t} songs"))), mine), pick_image(p))
}

fn spotify_cdn_url(url: &str) -> bool {
    let Some(rest) = url.strip_prefix("https://") else { return false };
    let host = rest.split('/').next().unwrap_or("");
    if host.is_empty() || host.contains('@') || host.contains(':') || !host.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.') {
        return false;
    }
    let h = host.to_ascii_lowercase();
    h.ends_with(".scdn.co") || h.ends_with(".spotifycdn.com")
}

fn detect_image_mime(b: &[u8]) -> Option<&'static str> {
    if b.len() >= 3 && b[0] == 0xFF && b[1] == 0xD8 && b[2] == 0xFF { Some("image/jpeg") }
    else if b.len() >= 8 && &b[..8] == b"\x89PNG\r\n\x1a\n" { Some("image/png") }
    else if b.len() >= 12 && &b[..4] == b"RIFF" && &b[8..12] == b"WEBP" { Some("image/webp") }
    else { None }
}

/// Fetches and caches a Spotify playlist cover thumbnail so the iCUE widget needs no extra domain permissions.
pub fn cover(url: &str) -> Option<(&'static str, Vec<u8>)> {
    if url.len() > 512 || !spotify_cdn_url(url) { return None; }
    if let Some(hit) = lock(&COVERS).as_ref().and_then(|m| m.get(url)).cloned() {
        return Some(hit);
    }
    let ans = request("GET", url, "", b"").ok()?;
    if ans.status != 200 || ans.body.is_empty() || ans.body.len() > 1_500_000 { return None; }
    let mime = detect_image_mime(&ans.body)?;
    let mut cache = lock(&COVERS);
    let map = cache.get_or_insert_default();
    if map.len() >= 120 { map.clear(); }
    map.insert(url.into(), (mime, ans.body.clone()));
    Some((mime, ans.body))
}
fn page(rows: Vec<Value>, more: bool) -> Value { json!({ "status": "ready", "items": rows, "more": more }) }

fn uri(u: &str) -> Option<(&str, &str)> {
    let (kind, id) = u.strip_prefix("spotify:")?.split_once(':')?;
    (["track", "album", "artist", "playlist", "episode", "show"].contains(&kind) && (8..=40).contains(&id.len()) && id.bytes().all(|b| b.is_ascii_alphanumeric())).then_some((kind, id))
}
/// Gives the answer and for how many seconds it stays true.
fn look(view: &str, link: &str, query: &str, offset: u32) -> Res<Option<(Value, u64)>> {
    let at = format!("limit=50&offset={offset}");
    let get = |path: String| call("GET", &path, None);
    let next = |r: &Value| r["next"].is_string();
    let inner = |r: &Value, name: &str, f: fn(&Value) -> Value| l(r, "/items").filter_map(|i| i.get(name).filter(|t| !t.is_null())).map(f).collect::<Vec<_>>();
    Ok(Some(match (view, uri(link)) {
        ("playlists", _) => { let r = get(format!("/me/playlists?{at}"))?; let me = if l(&r, "/items").next().is_some() { me()? } else { String::new() }; (page(l(&r, "/items").map(|p| playlist(p, &me)).collect(), next(&r)), 300) }
        ("liked", _) => { let r = get(format!("/me/tracks?{at}"))?; (page(inner(&r, "track", track), next(&r)), 60) }
        ("albums", _) => { let r = get(format!("/me/albums?{at}"))?; (page(inner(&r, "album", album), next(&r)), 300) }
        ("recent", _) => {
            let mut rows = inner(&get("/me/player/recently-played?limit=50".into())?, "track", track);
            let mut seen = std::collections::HashSet::new();
            rows.retain(|r| seen.insert(r["uri"].to_string()));
            (page(rows, false), 30)
        }
        ("open", Some(("album", id))) => { let r = get(format!("/albums/{id}/tracks?{at}"))?; (page(l(&r, "/items").map(track).collect(), next(&r)), 3600) }
        ("open", Some(("playlist", id))) => {
            let r = get(format!("/playlists/{id}/items?{at}"))?;
            let rows = l(&r, "/items").filter_map(|i| i.get("item").filter(|t| !t.is_null()).or(i.get("track"))).filter(|t| !s(t, "/uri").is_empty()).map(track).collect();
            (page(rows, next(&r)), 60)
        }
        ("search", _) => {
            let q: String = query.trim().chars().take(100).collect();
            if q.is_empty() { return Ok(Some((page(vec![], false), 0))); }
            let r = get(format!("/search?limit=10&type=track,playlist,album,artist&q={}", encode(&q)))?;
            let me = if l(&r, "/playlists/items").next().is_some() { me()? } else { String::new() };
            // Also surface matching personal playlists from the user's library at the top of Search -> Playlists.
            let ql = q.to_lowercase();
            let mut pls: Vec<Value> = Vec::new();
            let mut seen_pl = std::collections::HashSet::new();
            if let Ok(mine_raw) = get("/me/playlists?limit=50&offset=0".into()) {
                let uid = if me.is_empty() { self::me().unwrap_or_default() } else { me.clone() };
                for p in l(&mine_raw, "/items") {
                    let title = s(p, "/name").to_lowercase();
                    if title.contains(&ql) {
                        let item = playlist(p, &uid);
                        if seen_pl.insert(item["uri"].as_str().unwrap_or("").to_string()) { pls.push(item); }
                    }
                }
            }
            for p in l(&r, "/playlists/items") {
                let item = playlist(p, &me);
                if seen_pl.insert(item["uri"].as_str().unwrap_or("").to_string()) { pls.push(item); }
            }
            (json!({ "status": "ready", "more": false, "groups": {
                "songs": l(&r, "/tracks/items").map(track).collect::<Vec<_>>(), "playlists": pls,
                "albums": l(&r, "/albums/items").map(album).collect::<Vec<_>>(), "artists": l(&r, "/artists/items").map(artist).collect::<Vec<_>>() } }), 600)
        }
        _ => return Ok(None),
    }))
}
pub fn browse(view: &str, link: &str, query: &str, offset: u32) -> String {
    let key = format!("{view}\n{link}\n{}\n{offset}", query.trim());
    if let Some((until, text)) = lock(&PAGES).as_ref().and_then(|p| p.get(&key)) { if Instant::now() < *until { return text.clone(); } }
    match look(view, link, query, offset) {
        Ok(Some((v, keep))) => {
            let text = v.to_string();
            let mut pages = lock(&PAGES);
            let pages = pages.get_or_insert_default();
            pages.retain(|_, p| Instant::now() < p.0);
            if pages.len() > 60 { pages.clear(); }
            if keep > 0 { pages.insert(key, (Instant::now() + Duration::from_secs(keep), text.clone())); }
            text
        }
        Ok(None) => json!({ "status": "error", "error": "Unknown request." }).to_string(),
        Err(e) => match e.status {
            401 => json!({ "status": "login" }),
            429 => { let left = lock(&BLOCKED).map_or(0, |t| t.saturating_duration_since(Instant::now()).as_millis().div_ceil(1000)).max(1); json!({ "status": "error", "error": format!("Spotify asked for a break. Try again in {left}s.") }) }
            403 => json!({ "status": "error", "error": "Spotify won't share this one. It can still be played." }),
            0 => json!({ "status": "error", "error": e.text }),
            n => json!({ "status": "error", "error": format!("Spotify had a problem ({n}).") }),
        }.to_string(),
    }
}

/* ---------- playing ---------- */
fn tell_spotifast(link: &str) -> bool {
    if crate::testing() { return false; } // tests never drive the real player
    let Some(exe) = crate::process::running("spotifast") else { return false };
    let Ok(mut p) = std::process::Command::new(exe).args(["play-uri", link]).creation_flags(0x0800_0000).spawn() else { return false };
    for _ in 0..160 { if let Ok(Some(done)) = p.try_wait() { return done.success(); } std::thread::sleep(Duration::from_millis(50)); }
    false
}
fn device() -> Res<Option<String>> {
    let r = call("GET", "/me/player/devices", None)?;
    let all: Vec<&Value> = l(&r, "/devices").filter(|d| !s(d, "/id").is_empty()).collect();
    let first = |f: &dyn Fn(&Value) -> bool| all.iter().find(|d| f(d));
    let pick = first(&|d| d["is_active"] == true).or_else(|| first(&|d| s(d, "/name").to_lowercase().contains("spotifast"))).or_else(|| first(&|d| s(d, "/type") == "Computer")).or(all.first());
    Ok(pick.map(|d| encode(s(d, "/id"))))
}
fn no(why: &str) -> Value { json!({ "ok": false, "error": why }) }
/// link alone plays it. With context, plays that album or playlist from link. With list, plays those songs in order.
pub fn play(link: &str, context: Option<&str>, list: Option<Vec<&str>>) -> Value {
    if uri(link).is_none() || context.is_some_and(|c| uri(c).is_none()) || list.as_ref().is_some_and(|l| l.iter().any(|u| uri(u).is_none())) { return no("Unknown link."); }
    let start = |body: Value| -> Res<bool> { let Some(d) = device()? else { return Ok(false) }; call("PUT", &format!("/me/player/play?device_id={d}"), Some(body)).map(|_| true) };
    let mut why = "Open Spotifast or Spotify first.";
    let many = context.map(|c| json!({ "context_uri": c, "offset": { "uri": link } })).or_else(|| list.map(|l| json!({ "uris": l.into_iter().take(100).collect::<Vec<_>>() })));
    if let Some(body) = many {
        match start(body) { Ok(true) => return json!({ "ok": true }), Err(e) if e.status == 429 => why = "Spotify asked for a break.", _ => {} } // the song itself can still be started below
    }
    if tell_spotifast(link) || matches!(start(if link.starts_with("spotify:track:") { json!({ "uris": [link] }) } else { json!({ "context_uri": link }) }), Ok(true)) { return json!({ "ok": true }); }
    no(why)
}
pub fn queue(link: &str) -> Value {
    if uri(link).is_none() { return no("Unknown link."); }
    let r = device().and_then(|d| match d { Some(d) => call("POST", &format!("/me/player/queue?uri={}&device_id={d}", encode(link)), None).map(|_| true), None => Ok(false) });
    match r { Ok(true) => json!({ "ok": true }), Ok(false) => no("Open Spotifast or Spotify first."), Err(e) => no(if e.status == 429 { "Spotify asked for a break." } else { "Couldn't add that to the queue." }) }
}

/* ---------- the setup page, opened in a normal browser ---------- */
pub enum Setup { Go(String), Page(String) }
pub fn setup(path: &str, query: &str, form: Option<&str>) -> Setup {
    let get = |from: &str, name: &str| field(from, name).unwrap_or_default();
    let mut note = String::new();
    if path == "/callback" {
        if field(query, "error").is_some() { note = "Spotify sign-in was cancelled.".into(); }
        else { match finish(&get(query, "code"), &get(query, "state")) {
            Ok(()) => return Setup::Go("/spotify".into()),
            Err(e) => note = if e.text.starts_with('{') { "Spotify refused the sign-in. Check the Client ID and redirect URI.".into() } else { e.text },
        } }
    } else if let Some(f) = form {
        if !common::same(get(f, "nonce").as_bytes(), nonce().as_bytes()) { note = "That page was out of date. Please try again.".into(); }
        else if field(f, "off").is_some() { disconnect(); return Setup::Go("/spotify".into()); }
        else { match begin(&get(f, "id").trim().to_lowercase()) { Some(to) => return Setup::Go(to), None => note = "A Client ID is 32 letters and numbers. Please check it.".into() } }
    }
    let h = |t: &str| t.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;").replace('\'', "&#39;");
    let (connected, client) = login(|l| (!l.refresh.is_empty(), l.client.clone()));
    let hidden = format!("<form method=post action=/spotify><input type=hidden name=nonce value='{}'>", nonce());
    Setup::Page(format!("{}<h1>CONNECT SPOTIFY</h1>{}{}</html>", include_str!("setup.html").trim_end(),
        if note.is_empty() { String::new() } else { format!("<p class=n>{}</p>", h(&note)) },
        if connected { format!("<p>Spotify is connected. You can close this page.</p>{hidden}<button class=q name=off value=1>Disconnect</button></form>") }
        else { format!("<ol><li>Open the <a href='https://developer.spotify.com/dashboard' target=_blank rel=noopener>Spotify developer dashboard</a> and pick any app of yours, or create one, with <b>Web API</b> ticked.</li>\
<li>Choose <b>Edit</b>, add this redirect URI next to any already there, then <b>Save</b>:<br><code>{}</code></li><li>Copy the app's <b>Client ID</b> and paste it here:</li></ol>\
{hidden}<input name=id autocomplete=off spellcheck=false placeholder='Client ID, 32 characters' value='{}'><button>Connect</button></form>", redirect(), h(&client)) }))
}
