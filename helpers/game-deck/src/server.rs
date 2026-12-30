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

use crate::monitor::GameMonitor;

#[derive(Deserialize)]
struct ActionBody {
    #[serde(rename = "type")]
    action_type: Option<String>,
    appid: Option<u32>,
    force: Option<bool>,
    target: Option<String>,
}

pub struct HttpServer {
    port: u16,
    monitor: Arc<GameMonitor>,
    widget_dir: PathBuf,
    streams: Arc<Mutex<Vec<TcpStream>>>,
    stop: Arc<AtomicBool>,
}

impl HttpServer {
    pub fn new(port: u16, monitor: Arc<GameMonitor>, widget_dir: PathBuf) -> Arc<Self> {
        let streams: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        let streams_cb = Arc::clone(&streams);
        monitor.set_on_change(move |json| {
            let line = format!("{json}\n");
            let mut guard = streams_cb.lock().unwrap();
            guard.retain_mut(|s| s.write_all(line.as_bytes()).is_ok() && s.flush().is_ok());
        });
        Arc::new(Self {
            port,
            monitor,
            widget_dir,
            streams,
            stop: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn start(self: &Arc<Self>) -> std::io::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", self.port))?;

        let hb_streams = Arc::clone(&self.streams);
        let hb_stop = Arc::clone(&self.stop);
        thread::spawn(move || {
            while !hb_stop.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(8));
                let mut guard = hb_streams.lock().unwrap();
                guard.retain_mut(|s| s.write_all(b"\n").is_ok() && s.flush().is_ok());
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

        // DNS rebinding guard
        if let Some(host) = headers.get("host") {
            let h = host.to_ascii_lowercase();
            let ok_host =
                h == format!("127.0.0.1:{}", self.port) || h == format!("localhost:{}", self.port);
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

        let (path, _query) = raw_target.split_once('?').unwrap_or((raw_target, ""));

        if method == "GET" && path == "/events" {
            let _ = stream.set_read_timeout(None);
            let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
            let hdr = "HTTP/1.1 200 OK\r\n\
                Content-Type: application/x-ndjson; charset=utf-8\r\n\
                Cache-Control: no-store\r\n\
                Access-Control-Allow-Origin: *\r\n\
                Access-Control-Allow-Private-Network: true\r\n\
                X-Accel-Buffering: no\r\n\
                Connection: keep-alive\r\n\r\n";
            if stream.write_all(hdr.as_bytes()).is_err() {
                return;
            }
            let snap = format!("{}\n", self.monitor.snapshot_json());
            if stream.write_all(snap.as_bytes()).is_err() || stream.flush().is_err() {
                return;
            }
            let mut guard = self.streams.lock().unwrap();
            guard.push(stream);
            return;
        }

        if method == "GET" && (path == "/state" || path == "/health") {
            let body = self.monitor.snapshot_json();
            let _ = write_resp(
                &mut stream,
                200,
                "application/json; charset=utf-8",
                body.as_bytes(),
                "no-store",
            );
            return;
        }

        if method == "GET" && path.starts_with("/art/") {
            let rest = &path[5..];
            let mut segs = rest.split('/');
            let appid = segs.next().and_then(|s| s.parse::<u32>().ok());
            let kind = segs.next().unwrap_or("header");
            if let Some(id) = appid {
                if let Some(art_path) = self.monitor.resolve_art(id, kind) {
                    if let Ok(bytes) = fs::read(&art_path) {
                        let mime = match art_path
                            .extension()
                            .and_then(|e| e.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase()
                            .as_str()
                        {
                            "png" => "image/png",
                            "webp" => "image/webp",
                            _ => "image/jpeg",
                        };
                        let _ = write_resp(
                            &mut stream,
                            200,
                            mime,
                            &bytes,
                            "public, max-age=86400",
                        );
                        return;
                    }
                }
            }
            let _ = write_resp(&mut stream, 404, "text/plain", b"Not Found", "no-store");
            return;
        }

        if method == "POST" && path == "/action" {
            let content_len = headers
                .get("content-length")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(0)
                .min(65536);
            let mut body_buf = vec![0u8; content_len];
            if content_len > 0 {
                let _ = reader.read_exact(&mut body_buf);
            }
            let parsed: Result<ActionBody, _> = serde_json::from_slice(&body_buf);
            let resp_json = match parsed {
                Ok(act) => self.dispatch_action(act),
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

        if method == "GET" {
            self.serve_static(&mut stream, path);
            return;
        }

        let _ = write_resp(&mut stream, 405, "text/plain", b"Method Not Allowed", "no-store");
    }

    fn dispatch_action(&self, act: ActionBody) -> String {
        match act.action_type.as_deref().unwrap_or("") {
            "launch" => match act.appid {
                Some(id) => match self.monitor.launch_game(id) {
                    Ok(name) => serde_json::json!({ "ok": true, "name": name }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                },
                None => r#"{"ok":false,"error":"Missing appid"}"#.to_string(),
            },
            "focus" => match self.monitor.focus_running() {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            "minimize" => match self.monitor.minimize_running() {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            "close" => match self.monitor.close_running(act.force.unwrap_or(false)) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            "favorite" => match act.appid {
                Some(id) => {
                    let fav = self.monitor.toggle_favorite(id);
                    serde_json::json!({ "ok": true, "favorite": fav }).to_string()
                }
                None => r#"{"ok":false,"error":"Missing appid"}"#.to_string(),
            },
            "open_steam" => match self.monitor.open_steam(act.target.as_deref(), act.appid) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            "rescan" => {
                self.monitor.poll(true);
                r#"{"ok":true}"#.to_string()
            }
            _ => r#"{"ok":false,"error":"Unknown action"}"#.to_string(),
        }
    }

    fn serve_static(&self, stream: &mut TcpStream, req_path: &str) {
        let rel = if req_path == "/" || req_path.is_empty() {
            "index.html"
        } else {
            req_path.trim_start_matches('/')
        };
        if rel.contains("..") {
            let _ = write_resp(stream, 403, "text/plain", b"Forbidden", "no-store");
            return;
        }
        let target = self.widget_dir.join(rel.replace('/', "\\"));
        let Ok(canon_root) = fs::canonicalize(&self.widget_dir) else {
            let _ = write_resp(stream, 404, "text/plain", b"Not Found", "no-store");
            return;
        };
        let Ok(canon_target) = fs::canonicalize(&target) else {
            let _ = write_resp(stream, 404, "text/plain", b"Not Found", "no-store");
            return;
        };
        if !canon_target.starts_with(&canon_root) || !canon_target.is_file() {
            let _ = write_resp(stream, 404, "text/plain", b"Not Found", "no-store");
            return;
        }
        let Ok(bytes) = fs::read(&canon_target) else {
            let _ = write_resp(stream, 500, "text/plain", b"Read Error", "no-store");
            return;
        };
        let _ = write_resp(stream, 200, mime_for(&canon_target), &bytes, "no-store");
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

fn mime_for(p: &Path) -> &'static str {
    match p
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "html" => "text/html; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "js" => "application/javascript; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        _ => "application/octet-stream",
    }
}

fn write_resp(
    stream: &mut TcpStream,
    code: u16,
    content_type: &str,
    body: &[u8],
    cache_control: &str,
) -> std::io::Result<()> {
    let reason = match code {
        200 => "OK",
        403 => "Forbidden",
        404 => "Not Found",
        405 => "Method Not Allowed",
        _ => "Error",
    };
    let hdr = format!(
        "HTTP/1.1 {code} {reason}\r\n\
         Content-Type: {content_type}\r\n\
         Content-Length: {}\r\n\
         Cache-Control: {cache_control}\r\n\
         Access-Control-Allow-Origin: *\r\n\
         Access-Control-Allow-Private-Network: true\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    stream.write_all(hdr.as_bytes())?;
    stream.write_all(body)?;
    stream.flush()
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
            may_call(&sent.map(|(k, v)| (k.to_string(), v.to_string())).collect(), 47870)
        };
        assert!(may("null", ICUE, "cross-site")); // the widget
        assert!(may("file://", ICUE, "cross-site"));
        assert!(may("", ICUE, "cross-site")); // its pictures
        assert!(may("http://127.0.0.1:47870", CHROME, "same-origin")); // the helper's own page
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
