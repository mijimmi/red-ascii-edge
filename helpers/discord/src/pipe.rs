//! Discord's local pipe. Reads and writes happen at the same time, so it is opened for overlapped use.
use serde_json::{json, Value};
use std::collections::HashMap;
use std::ptr::null_mut;
use std::sync::{mpsc, Mutex};
use std::time::Duration;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows_sys::Win32::System::IO::*;

pub struct Fail { pub message: String, pub code: Option<i64> }
impl From<&str> for Fail { fn from(s: &str) -> Self { Fail { message: s.into(), code: None } } }
pub type Answer = Result<Value, Fail>;

pub struct Link {
    pipe: HANDLE,
    writing: Mutex<HANDLE>, // the event used by writes
    waiting: Mutex<Option<HashMap<String, mpsc::Sender<Answer>>>>, // None once closed
}
unsafe impl Send for Link {}
unsafe impl Sync for Link {}

impl Link {
    pub fn open(names: &[String]) -> Option<Link> {
        for n in names {
            let h = unsafe { CreateFileW(common::wide(n).as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null_mut(), OPEN_EXISTING, FILE_FLAG_OVERLAPPED | SECURITY_SQOS_PRESENT | SECURITY_IDENTIFICATION, null_mut()) };
            if h != INVALID_HANDLE_VALUE {
                return Some(Link { pipe: h, writing: Mutex::new(unsafe { CreateEventW(null_mut(), 1, 0, null_mut()) }), waiting: Mutex::new(Some(HashMap::new())) });
            }
        }
        None
    }

    pub fn write(&self, op: u32, body: &Value) -> bool {
        let text = body.to_string();
        let mut all = Vec::with_capacity(8 + text.len());
        all.extend_from_slice(&op.to_le_bytes());
        all.extend_from_slice(&(text.len() as u32).to_le_bytes());
        all.extend_from_slice(text.as_bytes());
        let event = self.writing.lock().unwrap();
        let mut at = 0;
        while at < all.len() {
            unsafe {
                let mut o: OVERLAPPED = std::mem::zeroed();
                o.hEvent = *event;
                let mut n = 0;
                if WriteFile(self.pipe, all[at..].as_ptr(), (all.len() - at) as u32, null_mut(), &mut o) == 0 {
                    if GetLastError() != ERROR_IO_PENDING { return false; }
                    if WaitForSingleObject(*event, 5000) != WAIT_OBJECT_0 { CancelIoEx(self.pipe, &o); GetOverlappedResult(self.pipe, &o, &mut n, 1); return false; }
                }
                if GetOverlappedResult(self.pipe, &o, &mut n, 1) == 0 || n == 0 { return false; }
                at += n as usize;
            }
        }
        true
    }

    /// Asks Discord for something without waiting for the answer.
    pub fn send(&self, cmd: &str, args: Value, evt: Option<&str>) -> mpsc::Receiver<Answer> {
        let (tx, rx) = mpsc::channel();
        let nonce = common::uuid();
        let mut m = json!({ "cmd": cmd, "args": args, "nonce": nonce });
        if let Some(e) = evt { m["evt"] = e.into(); }
        match self.waiting.lock().unwrap().as_mut() {
            Some(w) => { w.insert(nonce, tx); }
            None => { let _ = tx.send(Err("Discord is not open.".into())); return rx; }
        }
        self.write(1, &m);
        rx
    }
    pub fn call_for(&self, cmd: &str, args: Value, wait: u64) -> Answer { finish(self.send(cmd, args, None), wait) }
    pub fn call(&self, cmd: &str, args: Value) -> Answer { self.call_for(cmd, args, 10) }

    /// Hands every event to `on_event` until Discord goes away. Returns the reason Discord gave, if any.
    pub fn read(&self, mut on_event: impl FnMut(&str, Value)) -> Option<Value> {
        let event = unsafe { CreateEventW(null_mut(), 1, 0, null_mut()) };
        let (mut buf, mut tmp, mut reason) = (Vec::<u8>::new(), vec![0u8; 16384], None);
        'open: loop {
            let mut n = 0;
            unsafe {
                let mut o: OVERLAPPED = std::mem::zeroed();
                o.hEvent = event;
                if ReadFile(self.pipe, tmp.as_mut_ptr(), tmp.len() as u32, null_mut(), &mut o) == 0 && GetLastError() != ERROR_IO_PENDING { break; }
                if GetOverlappedResult(self.pipe, &o, &mut n, 1) == 0 { break; }
            }
            buf.extend_from_slice(&tmp[..n as usize]);
            while buf.len() >= 8 {
                let op = u32::from_le_bytes(buf[..4].try_into().unwrap());
                let len = u32::from_le_bytes(buf[4..8].try_into().unwrap()) as usize;
                if len > 64 << 20 { break 'open; }
                if buf.len() < 8 + len { break; }
                let msg = serde_json::from_slice::<Value>(&buf[8..8 + len]);
                buf.drain(..8 + len);
                let Ok(mut msg) = msg else { continue };
                match op {
                    3 => { self.write(4, &msg); }
                    2 => { reason = Some(msg); break 'open; }
                    1 => {
                        let who = msg["nonce"].as_str().and_then(|n| self.waiting.lock().unwrap().as_mut()?.remove(n));
                        let (evt, data) = (msg["evt"].as_str().unwrap_or("").to_string(), msg["data"].take());
                        if let Some(tx) = who {
                            let _ = tx.send(if evt == "ERROR" { Err(Fail { message: data["message"].as_str().unwrap_or("Discord refused that.").into(), code: data["code"].as_i64() }) } else { Ok(data) });
                        } else if msg["cmd"] == "DISPATCH" { on_event(&evt, data); }
                    }
                    _ => {}
                }
            }
            if buf.is_empty() && buf.capacity() > 65536 { buf = Vec::new(); } // big answers are rare; give the memory back
        }
        unsafe { CloseHandle(event); }
        for (_, tx) in self.waiting.lock().unwrap().take().into_iter().flatten() { let _ = tx.send(Err("Discord closed.".into())); }
        reason
    }
}
impl Drop for Link {
    fn drop(&mut self) { unsafe { CloseHandle(self.pipe); CloseHandle(*self.writing.get_mut().unwrap()); } }
}
pub fn finish(rx: mpsc::Receiver<Answer>, wait: u64) -> Answer {
    rx.recv_timeout(Duration::from_secs(wait)).unwrap_or_else(|_| Err("Discord did not answer.".into()))
}
