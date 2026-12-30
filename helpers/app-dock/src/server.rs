use std::collections::HashMap;
use std::fs;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use serde::Deserialize;

use crate::art::{ArtActionBody, ArtController};
use crate::icons::IconCache;
use crate::power;
use crate::search;
use crate::tracker::WindowTracker;
use crate::wooting::{WootingActionBody, WootingController};

#[derive(Deserialize)]
struct ActionBody {
    #[serde(rename = "type")]
    action_type: Option<String>,
    hwnd: Option<String>,
    id: Option<String>,
    preset: Option<String>,
    monitor: Option<usize>,
    key: Option<String>,
}

pub struct HttpServer {
    port: u16,
    tracker: Arc<WindowTracker>,
    icons: Arc<IconCache>,
    art: Arc<ArtController>,
    wooting: Arc<WootingController>,
    widget_dir: PathBuf,
    art_widget_dir: PathBuf,
    woot_widget_dir: PathBuf,
    power_key: String,
    dry_power: bool,
    streams: Arc<Mutex<Vec<TcpStream>>>,
    art_streams: Arc<Mutex<Vec<TcpStream>>>,
    woot_streams: Arc<Mutex<Vec<TcpStream>>>,
    stop: Arc<AtomicBool>,
}

impl HttpServer {
    pub fn new(
        port: u16,
        tracker: Arc<WindowTracker>,
        icons: Arc<IconCache>,
        art: Arc<ArtController>,
        wooting: Arc<WootingController>,
        widget_dir: PathBuf,
        art_widget_dir: PathBuf,
        woot_widget_dir: PathBuf,
        power_key: String,
        dry_power: bool,
    ) -> Arc<Self> {
        let streams: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        let streams_cb = Arc::clone(&streams);
        tracker.set_on_change(move |json| {
            let line = format!("{json}\n");
            let mut guard = streams_cb.lock().unwrap();
            guard.retain_mut(|s| s.write_all(line.as_bytes()).is_ok() && s.flush().is_ok());
        });
        let art_streams: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        let art_cb = Arc::clone(&art_streams);
        art.set_on_change(move |json| {
            let line = format!("{json}\n");
            let mut guard = art_cb.lock().unwrap();
            guard.retain_mut(|s| s.write_all(line.as_bytes()).is_ok() && s.flush().is_ok());
        });
        let woot_streams: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        let woot_cb = Arc::clone(&woot_streams);
        wooting.set_on_change(move |json| {
            let line = format!("{json}\n");
            let mut guard = woot_cb.lock().unwrap();
            guard.retain_mut(|s| s.write_all(line.as_bytes()).is_ok() && s.flush().is_ok());
        });
        Arc::new(Self {
            port,
            tracker,
            icons,
            art,
            wooting,
            widget_dir,
            art_widget_dir,
            woot_widget_dir,
            power_key,
            dry_power,
            streams,
            art_streams,
            woot_streams,
            stop: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn start(self: &Arc<Self>) -> std::io::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", self.port))?;

        // Heartbeat thread (8s newline beat for NDJSON clients)
        let hb_streams = Arc::clone(&self.streams);
        let hb_art = Arc::clone(&self.art_streams);
        let hb_woot = Arc::clone(&self.woot_streams);
        let hb_stop = Arc::clone(&self.stop);
        thread::spawn(move || {
            while !hb_stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(8));
                let mut guard = hb_streams.lock().unwrap();
                guard.retain_mut(|s| s.write_all(b"\n").is_ok() && s.flush().is_ok());
                drop(guard);
                let mut aguard = hb_art.lock().unwrap();
                aguard.retain_mut(|s| s.write_all(b"\n").is_ok() && s.flush().is_ok());
                drop(aguard);
                let mut wguard = hb_woot.lock().unwrap();
                wguard.retain_mut(|s| s.write_all(b"\n").is_ok() && s.flush().is_ok());
            }
        });

        let srv = Arc::clone(self);
        thread::spawn(move || {
            for incoming in listener.incoming() {
                if srv.stop.load(Ordering::Relaxed) {
                    break;
                }
                if let Ok(stream) = incoming {
                    let _ = stream.set_nodelay(true);
                    let s = Arc::clone(&srv);
                    thread::spawn(move || s.handle_client(stream));
                }
            }
        });

        Ok(())
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::Relaxed);
        let _ = TcpStream::connect(("127.0.0.1", self.port));
    }

    fn handle_client(&self, mut stream: TcpStream) {
        let _ = stream.set_read_timeout(Some(Duration::from_secs(10)));
        let mut reader = BufReader::new(match stream.try_clone() {
            Ok(c) => c,
            Err(_) => return,
        });

        let mut req_line = String::new();
        if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
            return;
        }
        let parts: Vec<&str> = req_line.split_whitespace().collect();
        if parts.len() < 2 {
            return;
        }
        let method = parts[0].to_ascii_uppercase();
        let raw_target = parts[1];

        let mut headers = HashMap::new();
        loop {
            let mut line = String::new();
            if reader.read_line(&mut line).unwrap_or(0) == 0 {
                break;
            }
            let trimmed = line.trim_end_matches(['\r', '\n']);
            if trimmed.is_empty() {
                break;
            }
            if let Some((k, v)) = trimmed.split_once(':') {
                headers.insert(k.trim().to_ascii_lowercase(), v.trim().to_string());
            }
        }

        // DNS rebinding guard: only accept loopback Host headers
        if let Some(host) = headers.get("host") {
            let h = host.to_ascii_lowercase();
            let ok_host = h == format!("127.0.0.1:{}", self.port)
                || h == format!("localhost:{}", self.port);
            if !ok_host {
                let _ = write_resp(&mut stream, 403, "text/plain", b"Forbidden", "no-store");
                return;
            }
        }

        if !may_call(&headers, self.port) {
            let _ = write_resp(&mut stream, 403, "text/plain", b"Forbidden", "no-store");
            return;
        }

        if method == "OPTIONS" {
            let resp = "HTTP/1.1 204 No Content\r\n\
                Access-Control-Allow-Origin: *\r\n\
                Access-Control-Allow-Methods: GET, POST, OPTIONS\r\n\
                Access-Control-Allow-Headers: Content-Type, Authorization\r\n\
                Access-Control-Allow-Private-Network: true\r\n\
                Access-Control-Max-Age: 600\r\n\
                Content-Length: 0\r\n\
                Connection: close\r\n\r\n";
            let _ = stream.write_all(resp.as_bytes());
            return;
        }

        let (path, query) = raw_target.split_once('?').unwrap_or((raw_target, ""));

        if method == "GET" && path == "/api/wooting/events" {
            self.handle_woot_events(stream);
            return;
        }

        if method == "GET" && path == "/api/wooting/state" {
            let json = self.wooting.snapshot_json();
            let _ = write_resp(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                json.as_bytes(),
                "no-store",
            );
            return;
        }

        if method == "POST" && path == "/api/wooting/action" {
            let len = headers
                .get("content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
                .min(16_384);
            let mut body = vec![0u8; len];
            if len > 0 && reader.read_exact(&mut body).is_err() {
                return;
            }
            let resp_json = match serde_json::from_slice::<WootingActionBody>(&body) {
                Ok(act) => self.wooting.dispatch(act),
                Err(_) => r#"{"ok":false,"error":"Invalid JSON"}"#.to_string(),
            };
            let _ = write_resp(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                resp_json.as_bytes(),
                "no-store",
            );
            return;
        }

        if method == "GET" && (path == "/wooting-preview" || path.starts_with("/wooting-preview/")) {
            let sub = path.strip_prefix("/wooting-preview").unwrap_or("/");
            let rel = if sub.is_empty() || sub == "/" { "/" } else { sub };
            self.serve_dir(&mut stream, &self.woot_widget_dir, rel);
            return;
        }

        if method == "GET" && path == "/api/art/events" {
            self.handle_art_events(stream);
            return;
        }

        if method == "GET" && path == "/api/art/state" {
            let json = self.art.snapshot_json();
            let _ = write_resp(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                json.as_bytes(),
                "no-store",
            );
            return;
        }

        if method == "POST" && path == "/api/art/action" {
            let len = headers
                .get("content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
                .min(16_384);
            let mut body = vec![0u8; len];
            if len > 0 && reader.read_exact(&mut body).is_err() {
                return;
            }
            let resp_json = match serde_json::from_slice::<ArtActionBody>(&body) {
                Ok(act) => self.art.dispatch(act),
                Err(_) => r#"{"ok":false,"error":"Invalid JSON"}"#.to_string(),
            };
            let _ = write_resp(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                resp_json.as_bytes(),
                "no-store",
            );
            return;
        }

        if method == "GET" && (path == "/art-preview" || path.starts_with("/art-preview/")) {
            let sub = path.strip_prefix("/art-preview").unwrap_or("/");
            let rel = if sub.is_empty() || sub == "/" { "/" } else { sub };
            self.serve_dir(&mut stream, &self.art_widget_dir, rel);
            return;
        }

        if method == "GET" && path == "/api/events" {
            self.handle_events(stream);
            return;
        }

        if method == "GET" && path == "/api/state" {
            let json = self.tracker.get_state_json();
            let _ = write_resp(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                json.as_bytes(),
                "no-store",
            );
            return;
        }

        if method == "GET" && path == "/api/icon" {
            let id = query_param(query, "id");
            if let Some(png) = self.icons.get_by_key(&id) {
                let _ = write_resp(
                    &mut stream,
                    200,
                    "image/png",
                    &png,
                    "public, max-age=86400",
                );
            } else {
                let _ = write_resp(&mut stream, 404, "text/plain", b"Not found", "no-store");
            }
            return;
        }

        if method == "POST" && path == "/api/action" {
            let len = headers
                .get("content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
                .min(16_384);
            let mut body = vec![0u8; len];
            if len > 0 && reader.read_exact(&mut body).is_err() {
                return;
            }
            let parsed: ActionBody =
                serde_json::from_slice(&body).unwrap_or(ActionBody {
                    action_type: None,
                    hwnd: None,
                    id: None,
                    preset: None,
                    monitor: None,
                    key: None,
                });
            if parsed.action_type.as_deref() == Some("power") {
                let origin = headers.get("origin").map(String::as_str);
                let done = if power::allowed(&self.power_key, parsed.key.as_deref(), origin, self.port) {
                    power::run(parsed.id.as_deref().unwrap_or(""), self.dry_power)
                } else {
                    Err("Not allowed. Import the App Dock widget again.")
                };
                let out = match done {
                    Ok(label) => serde_json::json!({ "ok": true, "action": "power", "label": label }),
                    Err(why) => serde_json::json!({ "ok": false, "action": "power", "error": why }),
                };
                let _ = write_resp(
                    &mut stream,
                    200,
                    "application/json; charset=utf-8",
                    out.to_string().as_bytes(),
                    "no-store",
                );
                return;
            }
            if parsed.action_type.as_deref() == Some("search-hotkey") {
                let origin = headers.get("origin").map(String::as_str);
                let done = if power::allowed(&self.power_key, parsed.key.as_deref(), origin, self.port) {
                    search::set_hotkey(parsed.id.as_deref().unwrap_or(""))
                } else {
                    Err("Not allowed. Import the App Dock widget again.")
                };
                let out = serde_json::json!({ "ok": done.is_ok(), "action": "search-hotkey", "error": done.err() });
                let _ = write_resp(
                    &mut stream,
                    200,
                    "application/json; charset=utf-8",
                    out.to_string().as_bytes(),
                    "no-store",
                );
                return;
            }
            let result = self.tracker.execute_action(
                parsed.action_type.as_deref().unwrap_or(""),
                parsed.hwnd.as_deref(),
                parsed.id.as_deref(),
                parsed.preset.as_deref(),
                parsed.monitor,
            );
            let out = serde_json::to_vec(&result).unwrap_or_else(|_| b"{}".to_vec());
            let _ = write_resp(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                &out,
                "no-store",
            );
            return;
        }

        if method == "GET" {
            self.serve_widget(&mut stream, path);
            return;
        }

        let _ = write_resp(&mut stream, 404, "text/plain", b"Not found", "no-store");
    }

    fn handle_events(&self, mut stream: TcpStream) {
        let _ = stream.set_read_timeout(None);
        let head = "HTTP/1.1 200 OK\r\n\
            Content-Type: application/x-ndjson; charset=utf-8\r\n\
            Cache-Control: no-store\r\n\
            Access-Control-Allow-Origin: *\r\n\
            Access-Control-Allow-Private-Network: true\r\n\
            Connection: keep-alive\r\n\r\n";
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let first = format!("{}\n", self.tracker.get_state_json());
        if stream.write_all(first.as_bytes()).is_err() || stream.flush().is_err() {
            return;
        }
        if let Ok(writer) = stream.try_clone() {
            self.streams.lock().unwrap().push(writer);
            let mut buf = [0u8; 16];
            while !self.stop.load(Ordering::Relaxed) {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        }
    }

    fn handle_woot_events(&self, mut stream: TcpStream) {
        let _ = stream.set_read_timeout(None);
        let head = "HTTP/1.1 200 OK\r\n\
            Content-Type: application/x-ndjson; charset=utf-8\r\n\
            Cache-Control: no-store\r\n\
            Access-Control-Allow-Origin: *\r\n\
            Access-Control-Allow-Private-Network: true\r\n\
            Connection: keep-alive\r\n\r\n";
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let first = format!("{}\n", self.wooting.snapshot_json());
        if stream.write_all(first.as_bytes()).is_err() || stream.flush().is_err() {
            return;
        }
        if let Ok(writer) = stream.try_clone() {
            self.woot_streams.lock().unwrap().push(writer);
            let mut buf = [0u8; 16];
            while !self.stop.load(Ordering::Relaxed) {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        }
    }

    fn handle_art_events(&self, mut stream: TcpStream) {
        let _ = stream.set_read_timeout(None);
        let head = "HTTP/1.1 200 OK\r\n\
            Content-Type: application/x-ndjson; charset=utf-8\r\n\
            Cache-Control: no-store\r\n\
            Access-Control-Allow-Origin: *\r\n\
            Access-Control-Allow-Private-Network: true\r\n\
            Connection: keep-alive\r\n\r\n";
        if stream.write_all(head.as_bytes()).is_err() {
            return;
        }
        let first = format!("{}\n", self.art.snapshot_json());
        if stream.write_all(first.as_bytes()).is_err() || stream.flush().is_err() {
            return;
        }
        if let Ok(writer) = stream.try_clone() {
            self.art_streams.lock().unwrap().push(writer);
            let mut buf = [0u8; 16];
            while !self.stop.load(Ordering::Relaxed) {
                match stream.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        }
    }

    fn serve_widget(&self, stream: &mut TcpStream, url_path: &str) {
        self.serve_dir(stream, &self.widget_dir, url_path);
    }

    fn serve_dir(&self, stream: &mut TcpStream, base_dir: &Path, url_path: &str) {
        let rel = if url_path == "/" {
            "index.html".to_string()
        } else {
            percent_decode(url_path.trim_start_matches('/'))
        };
        if rel.contains("..") {
            let _ = write_resp(stream, 403, "text/plain", b"Forbidden", "no-store");
            return;
        }
        let target = base_dir.join(&rel);
        let Ok(root_canon) = fs::canonicalize(base_dir) else {
            let _ = write_resp(stream, 404, "text/plain", b"Not found", "no-store");
            return;
        };
        let Ok(target_canon) = fs::canonicalize(&target) else {
            let _ = write_resp(stream, 404, "text/plain", b"Not found", "no-store");
            return;
        };
        if !target_canon.starts_with(&root_canon) || !target_canon.is_file() {
            let _ = write_resp(stream, 404, "text/plain", b"Not found", "no-store");
            return;
        }
        let Ok(data) = fs::read(&target_canon) else {
            let _ = write_resp(stream, 500, "text/plain", b"Read error", "no-store");
            return;
        };
        let mime = mime_for(&target_canon);
        let _ = write_resp(stream, 200, mime, &data, "no-store");
    }
}

/// Any web page can send requests to this PC, so only three kinds of caller get in: the iCUE widget, the
/// helper's own page, and programs that aren't browsers. A website's origin always starts with http. In a
/// sandboxed frame it can say "null" instead, but it can't fake iCUE's browser name.
fn may_call(headers: &HashMap<String, String>, port: u16) -> bool {
    let get = |name: &str| headers.get(name).map_or("", String::as_str);
    let origin = get("origin");
    if origin == format!("http://127.0.0.1:{port}") || origin == format!("http://localhost:{port}") {
        return true;
    }
    let website = origin.get(..4).is_some_and(|o| o.eq_ignore_ascii_case("http"));
    if !website && get("user-agent").contains("QtWebEngine") {
        return true;
    }
    // Pictures, links and frames on other sites come without an origin, but browsers mark where they are from.
    origin.is_empty() && matches!(get("sec-fetch-site"), "" | "none" | "same-origin")
}

fn write_resp(
    stream: &mut TcpStream,
    status: u16,
    content_type: &str,
    body: &[u8],
    cache_control: &str,
) -> std::io::Result<()> {
    let reason = match status {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        _ => "Error",
    };
    let head = format!(
        "HTTP/1.1 {status} {reason}\r\n\
        Content-Type: {content_type}\r\n\
        Content-Length: {}\r\n\
        Cache-Control: {cache_control}\r\n\
        Access-Control-Allow-Origin: *\r\n\
        Access-Control-Allow-Private-Network: true\r\n\
        Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(head.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
}

fn mime_for(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "js" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "svg" => "image/svg+xml",
        "json" => "application/json; charset=utf-8",
        "png" => "image/png",
        _ => "application/octet-stream",
    }
}

fn query_param(query: &str, key: &str) -> String {
    for part in query.split('&') {
        if let Some((k, v)) = part.split_once('=') {
            if k.eq_ignore_ascii_case(key) {
                return percent_decode(v);
            }
        }
    }
    String::new()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(b) = u8::from_str_radix(hex, 16) {
                    out.push(b);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn websites_are_refused() {
        const ICUE: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) QtWebEngine/6.8 Chrome/122.0 Safari/537.36";
        const CHROME: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) Chrome/140.0 Safari/537.36";
        let may = |origin: &str, agent: &str, site: &str| {
            let all = [("origin", origin), ("user-agent", agent), ("sec-fetch-site", site)];
            let sent = all.iter().filter(|h| !h.1.is_empty());
            may_call(&sent.map(|(k, v)| (k.to_string(), v.to_string())).collect(), 47865)
        };
        assert!(may("null", ICUE, "cross-site")); // the widget
        assert!(may("file://", ICUE, "cross-site"));
        assert!(may("", ICUE, "cross-site")); // its pictures
        assert!(may("http://127.0.0.1:47865", CHROME, "same-origin")); // the helper's own page
        assert!(may("", CHROME, "none")); // its address typed in
        assert!(may("", CHROME, "same-origin"));
        assert!(may("", "", "")); // a program

        assert!(!may("https://example.com", CHROME, "cross-site"));
        assert!(!may("https://example.com", ICUE, "cross-site"));
        assert!(!may("null", CHROME, "cross-site")); // a sandboxed frame
        assert!(!may("null", "", ""));
        assert!(!may("", CHROME, "cross-site")); // a picture, link or frame
        assert!(!may("", CHROME, "same-site"));
        assert!(!may("http://127.0.0.1:3000", CHROME, "same-site"));
    }
}
