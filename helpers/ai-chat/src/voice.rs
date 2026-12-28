//! Voice in: Whisper on this PC (voice.py). Voice out: the Windows voices, used directly.
//! Both start on first use and end by themselves when they have not been used for a while.
use serde_json::{json, Value};
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

const EAR_REST: Duration = Duration::from_secs(120); // Whisper holds hundreds of MB, so do not keep it around
const MOUTH_REST: Duration = Duration::from_secs(15);

struct Voice {
    phase: &'static str, level: f64, text: Option<String>, error: Option<String>, speaking: bool,
    ear: Option<ChildStdin>, run: u32, used: Option<Instant>, mouth: Option<Sender<Say>>,
}
static VOICE: Mutex<Voice> = Mutex::new(Voice { phase: "idle", level: 0.0, text: None, error: None, speaking: false, ear: None, run: 0, used: None, mouth: None });
fn voice() -> MutexGuard<'static, Voice> { VOICE.lock().unwrap_or_else(|e| e.into_inner()) }
impl Voice {
    fn set(&mut self, phase: &'static str, error: Option<String>) { (self.phase, self.level, self.text, self.error) = (phase, 0.0, None, error); }
    fn view(&self) -> Value { json!({ "phase": self.phase, "level": self.level, "text": self.text, "error": self.error }) }
    fn tell(&mut self, what: &str) { self.used = Some(Instant::now()); if let Some(i) = &mut self.ear { let _ = i.write_all(what.as_bytes()); } }
}
fn python() -> std::path::PathBuf { crate::home().join(r".venv\Scripts\python.exe") }

pub fn status() -> Value { let s = voice(); json!({ "canListen": python().exists(), "phase": s.phase, "speaking": s.speaking }) }

fn start_ear(s: &mut Voice) -> std::io::Result<()> {
    if s.ear.is_some() { return Ok(()); }
    let mut child = Command::new(python()).arg("-u").arg(crate::home().join(r"bridge\voice.py")).arg(crate::home().join("models"))
        .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null()).creation_flags(crate::NO_WINDOW).spawn()?;
    s.run += 1;
    s.ear = child.stdin.take();
    let (run, out) = (s.run, child.stdout.take().unwrap());
    common::go(move || hear(child, out, run));
    common::go(move || loop {
        std::thread::sleep(Duration::from_secs(20));
        let mut s = voice();
        if s.ear.is_none() || s.run != run { return; }
        if s.phase == "idle" && s.used.is_none_or(|u| u.elapsed() > EAR_REST) { s.ear = None; return; } // closing its input ends it
    });
    Ok(())
}
fn hear(mut child: Child, out: ChildStdout, run: u32) {
    for line in BufReader::new(out).lines().map_while(Result::ok) {
        let Ok(e) = serde_json::from_str::<Value>(&line) else { continue };
        let mut s = voice();
        if s.run != run { continue; }
        s.phase = match e["phase"].as_str() { Some("listening") => "listening", Some("transcribing") => "transcribing", _ => "idle" };
        s.level = e["level"].as_f64().unwrap_or(0.0);
        s.text = e["text"].as_str().map(Into::into);
        s.error = e["error"].as_str().map(Into::into);
        s.used = Some(Instant::now());
    }
    let _ = child.wait();
    let mut s = voice();
    if s.run == run {
        s.ear = None;
        if s.phase != "idle" { s.set("idle", Some("Voice input stopped. Tap the microphone to try again.".into())); }
    }
}

pub fn listen() -> Value {
    if !python().exists() { return json!({ "phase": "idle", "error": "Voice input is not installed. Run install again." }); }
    hush();
    let mut s = voice();
    s.set("starting", None);
    if let Err(e) = start_ear(&mut s) { s.set("idle", Some(format!("Voice input could not start: {e}"))); }
    s.tell("start\n");
    s.view()
}
pub fn finish() -> Value { let mut s = voice(); s.tell("finish\n"); s.view() }
pub fn cancel() -> Value { let mut s = voice(); s.tell("cancel\n"); s.set("idle", None); s.view() }
pub fn poll() -> Value {
    let mut s = voice();
    let mut out = s.view();
    out["speaking"] = s.speaking.into();
    if s.text.is_some() || s.error.is_some() { s.set("idle", None); } // hand over once
    out
}

/// Say prose, not markup.
fn speakable(t: &str) -> String {
    let plain: String = t.split("```").enumerate().map(|(i, part)| {
        if i % 2 == 1 {
            if part.trim_start().starts_with("choices") { " " } else { " Code is on screen. " }
        } else { part }
    }).collect();
    let (mut out, mut rest) = (String::new(), plain.as_str());
    while let Some(c) = rest.chars().next() {
        // [words](address)
        let link = rest.strip_prefix('[').and_then(|r| r.split_once(']')).filter(|(w, _)| !w.is_empty())
            .and_then(|(w, r)| r.strip_prefix('(')?.split_once(')').filter(|(a, _)| !a.is_empty()).map(|(_, r)| (w, r)));
        if let Some((words, after)) = link { out.extend(words.chars().filter(|c| !"*_`#>|".contains(*c))); rest = after; continue; }
        if rest.starts_with("http://") || rest.starts_with("https://") {
            out.push_str("link");
            rest = &rest[rest.find(char::is_whitespace).unwrap_or(rest.len())..];
            continue;
        }
        if !"*_`#>|".contains(c) { out.push(c); }
        rest = &rest[c.len_utf8()..];
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(3000).collect()
}

enum Say { Text { claude: bool, text: String }, Hush }
pub fn speak(text: &str, app: &str) -> Value {
    let text = speakable(text);
    if text.is_empty() { return json!({}); }
    let mut s = voice();
    s.speaking = true;
    let job = Say::Text { claude: app == "claude", text };
    let Some(job) = (match &s.mouth { Some(m) => m.send(job).err().map(|e| e.0), None => Some(job) }) else { return json!({}) };
    let (tx, rx) = channel();
    let _ = tx.send(job);
    s.mouth = Some(tx);
    common::go(move || if let Err(e) = mouth(&rx) {
        crate::log(&format!("speech: {e}"));
        let mut s = voice();
        s.speaking = false;
        s.mouth = None;
    });
    json!({})
}
pub fn hush() -> Value {
    let mut s = voice();
    if let Some(m) = &s.mouth { let _ = m.send(Say::Hush); }
    s.speaking = false;
    json!({})
}

fn mouth(jobs: &Receiver<Say>) -> windows::core::Result<()> {
    use windows::core::{w, HSTRING, PCWSTR};
    use windows::Win32::Media::Speech::*;
    use windows::Win32::System::Com::*;
    unsafe {
        CoInitializeEx(None, COINIT_MULTITHREADED).ok()?;
        let voices: ISpObjectTokenCategory = CoCreateInstance(&SpObjectTokenCategory, None, CLSCTX_ALL)?;
        voices.SetId(w!("HKEY_LOCAL_MACHINE\\SOFTWARE\\Microsoft\\Speech\\Voices"), false)?;
        // One voice per app, so you can tell them apart: the first installed one for Claude, the last for Antigravity.
        let list = voices.EnumTokens(PCWSTR::null(), PCWSTR::null())?;
        let mut n = 0;
        list.GetCount(&mut n)?;
        let mut tokens = vec![];
        for i in 0..n {
            let t = list.Item(i)?;
            let id = t.GetId()?;
            tokens.push((id.to_string().unwrap_or_default(), t));
            CoTaskMemFree(Some(id.0 as *const _));
        }
        tokens.sort_by(|a, b| a.0.cmp(&b.0));
        let speaker: ISpVoice = CoCreateInstance(&SpVoice, None, CLSCTX_ALL)?;
        speaker.SetRate(1)?;
        loop {
            let talking = voice().speaking;
            match jobs.recv_timeout(if talking { Duration::from_millis(150) } else { MOUTH_REST }) {
                Ok(Say::Hush) => speaker.Speak(PCWSTR::null(), (SPF_ASYNC.0 | SPF_PURGEBEFORESPEAK.0) as u32, None)?,
                Ok(Say::Text { claude, text }) => {
                    if let Some((_, t)) = if claude { tokens.first() } else { tokens.last() } { speaker.SetVoice(t)?; }
                    speaker.Speak(&HSTRING::from(text), (SPF_ASYNC.0 | SPF_IS_NOT_XML.0) as u32, None)?;
                }
                Err(RecvTimeoutError::Timeout) if talking => if silent(&speaker) {
                    let mut s = voice();
                    match jobs.try_recv() { Err(_) => s.speaking = false, Ok(Say::Hush) => {}, Ok(j) => if let Some(m) = &s.mouth { let _ = m.send(j); } }
                },
                Err(_) => { let mut s = voice(); if !s.speaking { s.mouth = None; return Ok(()); } } // rested long enough
            }
        }
    }
}

/// Nothing being said and nothing waiting to be said.
fn silent(speaker: &windows::Win32::Media::Speech::ISpVoice) -> bool {
    let mut st = windows::Win32::Media::Speech::SPVOICESTATUS::default();
    unsafe { speaker.GetStatus(&mut st, std::ptr::null_mut()) }.is_ok() && st.dwRunningState == 1 && st.ulCurrentStream == st.ulLastStreamQueued
}

#[cfg(test)]
mod tests {
    #[test]
    fn prose() {
        assert_eq!(super::speakable("**Hi** [th*er*e](http://x.y) see https://a.b/c now\n```js\nx\n```\n# End [x]"), "Hi there see link now Code is on screen. End [x]");
        assert_eq!(super::speakable("```open"), "Code is on screen.");
        assert_eq!(super::speakable("Pick one?\n```choices\n[\"Yes\",\"No\"]\n```"), "Pick one?");
    }
}
