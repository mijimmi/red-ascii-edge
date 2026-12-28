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

use crate::icons::IconCache;
use crate::tracker::WindowTracker;

#[derive(Deserialize)]
struct ActionBody {
    #[serde(rename = "type")]
    action_type: Option<String>,
    hwnd: Option<String>,
    id: Option<String>,
    preset: Option<String>,
    monitor: Option<usize>,
}

pub struct HttpServer {
    port: u16,
    tracker: Arc<WindowTracker>,
    icons: Arc<IconCache>,
    widget_dir: PathBuf,
    streams: Arc<Mutex<Vec<TcpStream>>>,
    stop: Arc<AtomicBool>,
}

impl HttpServer {
    pub fn new(
        port: u16,
        tracker: Arc<WindowTracker>,
        icons: Arc<IconCache>,
        widget_dir: PathBuf,
    ) -> Arc<Self> {
        let streams: Arc<Mutex<Vec<TcpStream>>> = Arc::new(Mutex::new(Vec::new()));
        let streams_cb = Arc::clone(&streams);
        tracker.set_on_change(move |json| {
            let line = format!("{json}\n");
            let mut guard = streams_cb.lock().unwrap();
            guard.retain_mut(|s| s.write_all(line.as_bytes()).is_ok() && s.flush().is_ok());
        });
        Arc::new(Self {
            port,
            tracker,
            icons,
            widget_dir,
            streams,
            stop: Arc::new(AtomicBool::new(false)),
        })
    }

    pub fn start(self: &Arc<Self>) -> std::io::Result<()> {
        let listener = TcpListener::bind(("127.0.0.1", self.port))?;

        // Heartbeat thread (8s newline beat for NDJSON clients)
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
                });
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

    fn serve_widget(&self, stream: &mut TcpStream, url_path: &str) {
        let rel = if url_path == "/" {
            "index.html".to_string()
        } else {
            percent_decode(url_path.trim_start_matches('/'))
        };
        if rel.contains("..") {
            let _ = write_resp(stream, 403, "text/plain", b"Forbidden", "no-store");
            return;
        }
        let target = self.widget_dir.join(&rel);
        let Ok(root_canon) = fs::canonicalize(&self.widget_dir) else {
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
