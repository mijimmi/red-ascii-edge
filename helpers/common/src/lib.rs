//! Shared by the widget helpers: a tiny loopback web server, one-shot HTTPS through Windows, and small odds and ends.
//! Everything here blocks on the operating system. Nothing polls, so an idle helper uses no CPU at all.
use std::io::{ErrorKind, Read, Write};
use std::net::{Shutdown, TcpListener, TcpStream};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub fn now_ms() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Threads here do very little, so they get a small stack.
pub fn go(f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(f);
}

pub fn random(buf: &mut [u8]) {
    use windows_sys::Win32::Security::Cryptography::*;
    let r = unsafe { BCryptGenRandom(std::ptr::null_mut(), buf.as_mut_ptr(), buf.len() as u32, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    assert!(r == 0, "no randomness");
}
pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}
pub fn uuid() -> String {
    let mut b = [0u8; 16];
    random(&mut b);
    b[6] = b[6] & 0x0f | 0x40;
    b[8] = b[8] & 0x3f | 0x80;
    let h = hex(&b);
    format!("{}-{}-{}-{}-{}", &h[..8], &h[8..12], &h[12..16], &h[16..20], &h[20..])
}
/// Compares without giving away, through timing, where two secrets differ.
pub fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |d, (x, y)| d | (x ^ y)) == 0
}

/// Lets Windows run this process on its efficient cores at low clocks, behind whatever the user is doing.
pub fn stay_out_of_the_way() {
    use windows_sys::Win32::System::Threading::*;
    unsafe {
        let me = GetCurrentProcess();
        SetPriorityClass(me, BELOW_NORMAL_PRIORITY_CLASS);
        let s = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        };
        SetProcessInformation(me, ProcessPowerThrottling, &s as *const _ as *const _, std::mem::size_of_val(&s) as u32);
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

/// "2026-12-28T14:31:40.742Z" (or with +hh:mm) to milliseconds since 1970.
pub fn parse_iso(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    let n = |a: usize, z: usize| -> Option<i64> { s.get(a..z)?.parse().ok() };
    if b.len() < 19 || b[4] != b'-' || b[7] != b'-' || b[13] != b':' || b[16] != b':' { return None; }
    let (y, m, d) = (n(0, 4)?, n(5, 7)?, n(8, 10)?);
    // Days from civil date, Howard Hinnant's method.
    let y2 = if m <= 2 { y - 1 } else { y };
    let era = y2.div_euclid(400);
    let yoe = y2 - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let days = era * 146097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719468;
    let mut ms = (days * 86400 + n(11, 13)? * 3600 + n(14, 16)? * 60 + n(17, 19)?) * 1000;
    let mut rest = &s[19..];
    if let Some(f) = rest.strip_prefix('.') {
        let len = f.bytes().take_while(u8::is_ascii_digit).count();
        ms += format!("{:0<3}", &f[..len]).get(..3)?.parse::<i64>().ok()?;
        rest = &f[len..];
    }
    if let (Some(sign), Some(h)) = (rest.chars().next().filter(|c| "+-".contains(*c)), rest.get(1..3)) {
        let off = h.parse::<i64>().ok()? * 60 + rest.trim_start_matches(['+', '-']).get(2..).map(|m| m.trim_start_matches(':')).and_then(|m| m.parse().ok()).unwrap_or(0);
        ms -= if sign == '+' { off } else { -off } * 60000;
    }
    Some(ms)
}

/* ---------- web server ---------- */

pub struct Req {
    pub method: String,
    pub url: String,
    headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The body was larger than allowed and was not read.
    pub too_big: bool,
}
impl Req {
    pub fn header(&self, name: &str) -> &str {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map_or("", |(_, v)| v)
    }
    pub fn path(&self) -> &str {
        self.url.split('?').next().unwrap_or("")
    }
}

pub struct Conn {
    pub sock: TcpStream,
    buf: Vec<u8>,
    close: bool,
}
impl Conn {
    pub fn reply(&mut self, status: u16, headers: &str, body: &[u8]) {
        let mut out = head(status, headers, &format!("Content-Length: {}\r\n{}", body.len(), if self.close { "Connection: close\r\n" } else { "" }));
        out.extend_from_slice(body);
        if self.sock.write_all(&out).is_err() { self.close = true; }
    }
    /// Starts an answer of unknown length. Write to the returned handle with `chunk`; the connection closes afterwards.
    pub fn stream(&mut self, headers: &str) -> Option<TcpStream> {
        self.close = true;
        self.sock.write_all(&head(200, headers, "Transfer-Encoding: chunked\r\nConnection: close\r\n")).ok()?;
        self.sock.try_clone().ok()
    }
    /// Sleeps until the other side hangs up, sends something, or the time is over.
    pub fn wait(&mut self, limit: Option<Duration>) -> Waited {
        if !self.buf.is_empty() { return Waited::Data; }
        let _ = self.sock.set_read_timeout(limit);
        match self.sock.peek(&mut [0]) {
            Ok(0) => Waited::Gone,
            Ok(_) => Waited::Data,
            Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => Waited::Time,
            Err(_) => Waited::Gone,
        }
    }
    pub fn close(&mut self) { self.close = true; }
}
#[derive(PartialEq, Debug)]
pub enum Waited { Gone, Data, Time }

pub fn head(status: u16, headers: &str, more: &str) -> Vec<u8> {
    format!("HTTP/1.1 {status} {}\r\n{headers}{more}\r\n", if status < 400 { "OK" } else { "Error" }).into_bytes()
}
pub fn chunk(sock: &mut TcpStream, data: &[u8]) -> std::io::Result<()> {
    let mut out = format!("{:x}\r\n", data.len()).into_bytes();
    out.extend_from_slice(data);
    out.extend_from_slice(b"\r\n");
    sock.write_all(&out)
}

fn read_req(c: &mut Conn, max: usize) -> Option<Req> {
    let _ = c.sock.set_read_timeout(Some(Duration::from_secs(20))); // widgets ask every few seconds, so keep the line open
    let mut tmp = [0u8; 4096];
    let end = loop {
        if let Some(i) = c.buf.windows(4).position(|w| w == b"\r\n\r\n") { break i; }
        if c.buf.len() > 32768 { return None; }
        match c.sock.read(&mut tmp) { Ok(n) if n > 0 => c.buf.extend_from_slice(&tmp[..n]), _ => return None }
    };
    let text = String::from_utf8_lossy(&c.buf[..end]).into_owned();
    c.buf.drain(..end + 4);
    let mut lines = text.split("\r\n");
    let mut first = lines.next()?.split(' ');
    let mut r = Req {
        method: first.next()?.into(), url: first.next()?.into(), body: vec![], too_big: false,
        headers: lines.filter_map(|l| l.split_once(':')).map(|(k, v)| (k.trim().into(), v.trim().into())).collect(),
    };
    if !r.header("transfer-encoding").is_empty() { return None; } // browsers send a length with the bodies the widgets use
    c.close = r.header("connection").eq_ignore_ascii_case("close");
    let len: usize = match r.header("content-length") { "" => 0, v => v.parse().ok()? };
    if len > max { r.too_big = true; c.close = true; return Some(r); }
    if r.header("expect").eq_ignore_ascii_case("100-continue") { c.sock.write_all(b"HTTP/1.1 100 Continue\r\n\r\n").ok()?; }
    while c.buf.len() < len {
        match c.sock.read(&mut tmp) { Ok(n) if n > 0 => c.buf.extend_from_slice(&tmp[..n]), _ => return None }
    }
    r.body = c.buf.drain(..len).collect();
    Some(r)
}

/// Answers requests for ever, one sleeping thread per open connection.
pub fn serve(listener: TcpListener, max_body: usize, handler: impl Fn(&Req, &mut Conn) + Send + Sync + 'static) {
    let handler = Arc::new(handler);
    for sock in listener.incoming() {
        let Ok(sock) = sock else { std::thread::sleep(Duration::from_millis(50)); continue };
        let handler = handler.clone();
        go(move || {
            let _ = sock.set_nodelay(true);
            let _ = sock.set_write_timeout(Some(Duration::from_secs(5)));
            let mut c = Conn { sock, buf: vec![], close: false };
            while let Some(r) = read_req(&mut c, max_body) {
                handler(&r, &mut c);
                if c.close { break; }
            }
            // Closing with unread input would drop the answer, so finish politely.
            let _ = c.sock.shutdown(Shutdown::Write);
            let _ = c.sock.set_read_timeout(Some(Duration::from_millis(500)));
            let mut tmp = [0u8; 4096];
            for _ in 0..64 { if !matches!(c.sock.read(&mut tmp), Ok(n) if n > 0) { break; } }
        });
    }
}

/* ---------- web client ---------- */

pub struct Answer { pub status: u32, pub body: Vec<u8>, pub retry_after: u32 }

/// One web request. Uses the Windows web stack, so nothing extra is loaded or bundled. Redirects are not followed.
pub fn request(method: &str, url: &str, headers: &str, body: &[u8]) -> Result<Answer, String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Networking::WinHttp::*;
    let (https, rest) = match url.split_once("://") { Some(("https", r)) => (true, r), Some(("http", r)) => (false, r), _ => return Err("Bad address.".into()) };
    let (host, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let (host, port) = match host.split_once(':') { Some((h, p)) => (h, p.parse().map_err(|_| "Bad address.")?), None => (host, if https { 443 } else { 80 }) };
    struct H(*mut core::ffi::c_void);
    impl Drop for H { fn drop(&mut self) { if !self.0.is_null() { unsafe { WinHttpCloseHandle(self.0); } } } }
    let fail = || format!("Could not reach the internet ({}).", std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
    unsafe {
        let s = H(WinHttpOpen(wide("widget-helper").as_ptr(), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, null(), null(), 0));
        if s.0.is_null() { return Err(fail()); }
        WinHttpSetTimeouts(s.0, 10000, 10000, 10000, 10000);
        let c = H(WinHttpConnect(s.0, wide(host).as_ptr(), port, 0));
        if c.0.is_null() { return Err(fail()); }
        let r = H(WinHttpOpenRequest(c.0, wide(method).as_ptr(), wide(path).as_ptr(), null(), null(), null(), if https { WINHTTP_FLAG_SECURE } else { 0 }));
        if r.0.is_null() { return Err(fail()); }
        for (option, value) in [(WINHTTP_OPTION_REDIRECT_POLICY, WINHTTP_OPTION_REDIRECT_POLICY_NEVER), (WINHTTP_OPTION_DECOMPRESSION, WINHTTP_DECOMPRESSION_FLAG_GZIP | WINHTTP_DECOMPRESSION_FLAG_DEFLATE)] {
            WinHttpSetOption(r.0, option, &value as *const u32 as *const _, 4);
        }
        let h = wide(headers);
        if WinHttpSendRequest(r.0, h.as_ptr(), u32::MAX, body.as_ptr() as *const _, body.len() as u32, body.len() as u32, 0) == 0
            || WinHttpReceiveResponse(r.0, null_mut()) == 0 { return Err(fail()); }
        let number = |what: u32| { let (mut n, mut size) = (0u32, 4u32); WinHttpQueryHeaders(r.0, what | WINHTTP_QUERY_FLAG_NUMBER, null(), &mut n as *mut _ as *mut _, &mut size, null_mut()); n };
        let (status, retry_after) = (number(WINHTTP_QUERY_STATUS_CODE), number(WINHTTP_QUERY_RETRY_AFTER));
        let (mut out, mut tmp, mut got) = (vec![], vec![0u8; 16384], 0u32);
        loop {
            if WinHttpReadData(r.0, tmp.as_mut_ptr() as *mut _, tmp.len() as u32, &mut got) == 0 { return Err(fail()); }
            if got == 0 || out.len() > 16 << 20 { break; }
            out.extend_from_slice(&tmp[..got as usize]);
        }
        Ok(Answer { status, body: out, retry_after })
    }
}
/// Posts a form and returns the status and body.
pub fn post_form(url: &str, form: &str) -> Result<(u32, Vec<u8>), String> {
    request("POST", url, "Content-Type: application/x-www-form-urlencoded", form.as_bytes()).map(|a| (a.status, a.body))
}
pub fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || b"-._~".contains(&b) { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}
/// Undoes %20 and friends.
pub fn unescape(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        match (b[i], s.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())) { (b'%', Some(c)) => { out.push(c); i += 3; } (c, _) => { out.push(c); i += 1; } }
    }
    String::from_utf8_lossy(&out).into_owned()
}
/// One value out of a query string or posted form.
pub fn field(form: &str, name: &str) -> Option<String> {
    form.split('&').map(|p| p.split_once('=').unwrap_or((p, ""))).find(|(k, _)| *k == name).map(|(_, v)| unescape(&v.replace('+', " ")))
}
pub fn base64(data: &[u8], web: bool) -> String {
    let abc: &[u8; 64] = if web { b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_" } else { b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/" };
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for c in data.chunks(3) {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        for i in 0..4 { if i <= c.len() { out.push(abc[(n >> (18 - 6 * i) & 63) as usize] as char); } else if !web { out.push('='); } }
    }
    out
}
pub fn form(pairs: &[(&str, &str)]) -> String {
    pairs.iter().map(|(k, v)| format!("{}={}", encode(k), encode(v))).collect::<Vec<_>>().join("&")
}

#[cfg(test)]
mod tests {
    #[test] #[ignore] fn https() { // needs the internet
        let (s, b) = super::post_form("https://discord.com/api/oauth2/token", &super::form(&[("grant_type", "x y&")])).unwrap();
        println!("{s} {}", String::from_utf8_lossy(&b));
        assert!((400..500).contains(&s));
    }
    #[test] fn encodings() {
        for (a, b) in [("", ""), ("f", "Zg=="), ("fo", "Zm8="), ("foo", "Zm9v"), ("foob", "Zm9vYg==")] { assert_eq!(super::base64(a.as_bytes(), false), b); }
        assert_eq!(super::base64(&[251, 255], true), "-_8");
        assert_eq!(super::field("a=1&q=caf%C3%A9+x%26&z", "q").as_deref(), Some("café x&"));
        assert_eq!(super::field("a=1", "q"), None);
    }
    #[test] fn dates() {
        assert_eq!(super::parse_iso("2026-12-28T14:31:40.742Z"), Some(1798468300742));
        assert_eq!(super::parse_iso("2026-12-28T22:31:40+08:00"), Some(1798468300000));
        assert_eq!(super::parse_iso("1970-01-01T00:00:00.123456789Z"), Some(123));
        assert_eq!(super::parse_iso("nope"), None);
    }
}
