//! The song that is playing (Spotify, browsers, any player Windows knows about) and its buttons.
//! Windows says when something changes, so the player itself is only asked then, and now and again to be sure.
use crate::log;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{Error, Result, RuntimeType, HRESULT};
use windows::Foundation::TypedEventHandler;
use windows::Media::{Control::{GlobalSystemMediaTransportControlsSession as Session, GlobalSystemMediaTransportControlsSessionManager as Manager, GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status}, MediaPlaybackAutoRepeatMode as Repeat};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct Song {
    source: String, title: String, artist: String, album: String, playing: bool, pos: f64, dur: f64,
    shuffle: bool, repeat: &'static str, can_seek: bool, can_shuffle: bool, can_repeat: bool, art_key: String,
    #[serde(skip)] rate: f64,
}
#[derive(Default)]
struct Media {
    mgr: Option<Manager>,
    heard: Vec<(Session, [Option<i64>; 3])>,
    song: Option<Song>,
    at: Option<Instant>,
    next: Option<Instant>,
    key: String,
    art: String,
    art_hash: u64,
    prev_art_hash: u64,
    changed_at: Option<Instant>,
}
static MEDIA: Mutex<Option<Media>> = Mutex::new(None);
static CHANGED: AtomicBool = AtomicBool::new(true);
static PROPS_CHANGED: AtomicBool = AtomicBool::new(true);
static SESSIONS: AtomicBool = AtomicBool::new(true);
fn media<R>(f: impl FnOnce(&mut Media) -> R) -> R { f(MEDIA.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default()) }

struct Moved<T>(T);
unsafe impl<T> Send for Moved<T> {} // these WinRT objects may be used from any thread
/// Waits for a player's answer, but not for ever.
fn wait<T: RuntimeType + 'static>(op: windows_future::IAsyncOperation<T>) -> Result<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    op.when(move |r| { let _ = tx.send(Moved(r)); })?;
    rx.recv_timeout(Duration::from_secs(3)).map(|r| r.0).unwrap_or_else(|_| { let _ = op.Cancel(); Err(Error::new(HRESULT(0x800705B4u32 as i32), "media session did not answer")) })
}
fn playing(s: &Session) -> bool { s.GetPlaybackInfo().and_then(|i| i.PlaybackStatus()).is_ok_and(|p| p == Status::Playing) }
fn spotify(s: &Session) -> bool { s.SourceAppUserModelId().is_ok_and(|n| n.to_string_lossy().to_lowercase().contains("spotify")) }
fn round(v: f64) -> f64 { (v * 100.0).round() / 100.0 }
fn soon() { CHANGED.store(true, SeqCst); }
fn soon_props() { PROPS_CHANGED.store(true, SeqCst); soon(); }
fn hash_bytes(b: &[u8]) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for &x in b { h ^= x as u64; h = h.wrapping_mul(0x100000001b3); }
    h
}

impl Media {
    fn art_key(&self) -> String {
        if self.art.is_empty() { String::new() } else { format!("{}#{:016x}", self.key, self.art_hash) }
    }
    fn waiting_art(&self) -> bool {
        self.changed_at.is_some_and(|t| t.elapsed() < Duration::from_secs(6))
            && (self.art.is_empty() || (self.prev_art_hash != 0 && self.art_hash == self.prev_art_hash))
    }
    fn manager(&mut self) -> Result<Manager> {
        if let Some(m) = &self.mgr { return Ok(m.clone()); }
        let m = wait(Manager::RequestAsync()?)?;
        m.SessionsChanged(&TypedEventHandler::new(|_, _| { SESSIONS.store(true, SeqCst); soon_props(); Ok(()) }))?;
        self.mgr = Some(m.clone());
        Ok(m)
    }
    /// Playing Spotify, then anything playing, then a paused Spotify, then whatever Windows calls current.
    fn pick(&mut self) -> Result<Option<Session>> {
        let m = self.manager()?;
        if SESSIONS.swap(false, SeqCst) || self.heard.is_empty() {
            for (s, t) in self.heard.drain(..) {
                if let Some(t) = t[0] { let _ = s.RemoveMediaPropertiesChanged(t); }
                if let Some(t) = t[1] { let _ = s.RemovePlaybackInfoChanged(t); }
                if let Some(t) = t[2] { let _ = s.RemoveTimelinePropertiesChanged(t); }
            }
            let all = m.GetSessions()?;
            for i in 0..all.Size()? {
                let s = all.GetAt(i)?;
                let t = [
                    s.MediaPropertiesChanged(&TypedEventHandler::new(|_, _| { soon_props(); Ok(()) })).ok(),
                    s.PlaybackInfoChanged(&TypedEventHandler::new(|_, _| { soon(); Ok(()) })).ok(),
                    s.TimelinePropertiesChanged(&TypedEventHandler::new(|_, _| { soon(); Ok(()) })).ok(),
                ];
                self.heard.push((s, t));
            }
        }
        let all: Vec<(&Session, bool, bool)> = self.heard.iter().map(|(s, _)| (s, spotify(s), playing(s))).collect();
        let hit = all.iter().find(|s| s.1 && s.2).or(all.iter().find(|s| s.2)).or(all.iter().find(|s| s.1)).map(|s| s.0.clone());
        Ok(hit.or_else(|| m.GetCurrentSession().ok()))
    }
    fn ask(&mut self, props_changed: bool) -> Result<Option<Song>> {
        let Some(s) = self.pick()? else {
            self.key.clear(); self.art.clear(); self.art_hash = 0; self.prev_art_hash = 0; self.changed_at = None;
            return Ok(None);
        };
        let p = wait(s.TryGetMediaPropertiesAsync()?)?;
        let (info, t, source) = (s.GetPlaybackInfo()?, s.GetTimelineProperties()?, s.SourceAppUserModelId()?.to_string_lossy());
        let (start, playing) = (t.StartTime()?.duration, info.PlaybackStatus()? == Status::Playing);
        let rate = info.PlaybackRate().and_then(|r| r.Value()).unwrap_or(1.0);
        let (dur, mut pos) = ((t.EndTime()?.duration - start) as f64 / 1e7, (t.Position()?.duration - start) as f64 / 1e7);
        if playing && dur > 0.0 { pos += (common::now_ms() as f64 / 1e3 + 11_644_473_600.0 - t.LastUpdatedTime()?.universal_time as f64 / 1e7) * rate; }
        let (title, artist, album) = (p.Title()?.to_string_lossy(), p.Artist()?.to_string_lossy(), p.AlbumTitle()?.to_string_lossy());
        let key = format!("{source}|{title}|{artist}|{album}");
        let track_changed = key != self.key;
        if track_changed {
            self.prev_art_hash = self.art_hash;
            self.key = key;
            self.art.clear();
            self.art_hash = 0;
            self.changed_at = Some(Instant::now());
        }
        // Players often publish the new title while still holding the previous track's thumbnail,
        // then swap the cover asynchronously. Re-check on MediaPropertiesChanged and briefly after a track change.
        if track_changed || props_changed || self.art.is_empty() || self.waiting_art() {
            match p.Thumbnail() {
                Ok(r) => match picture_bytes(&r) {
                    Ok(b) if b.len() >= 4 => {
                        let h = hash_bytes(&b);
                        if h != self.art_hash || self.art.is_empty() {
                            self.art = encode_picture(&b);
                            self.art_hash = h;
                        }
                    }
                    Ok(_) => { self.art.clear(); self.art_hash = 0; }
                    Err(e) => { log(&format!("art: {e}")); }
                },
                Err(_) => { self.art.clear(); self.art_hash = 0; }
            }
        }
        let (c, dur) = (info.Controls()?, dur.max(0.0));
        Ok(Some(Song {
            source, title, artist, album, playing, pos: round(pos.min(dur).max(0.0)), dur: round(dur),
            shuffle: info.IsShuffleActive().and_then(|r| r.Value()).unwrap_or(false),
            repeat: match repeat(&s) { Repeat::Track => "track", Repeat::List => "list", _ => "none" },
            can_seek: c.IsPlaybackPositionEnabled()?, can_shuffle: c.IsShuffleEnabled()?, can_repeat: c.IsRepeatEnabled()?,
            art_key: self.art_key(), rate,
        }))
    }
}
fn repeat(s: &Session) -> Repeat { s.GetPlaybackInfo().and_then(|i| i.AutoRepeatMode()).and_then(|r| r.Value()).unwrap_or(Repeat::None) }

fn picture_bytes(r: &IRandomAccessStreamReference) -> Result<Vec<u8>> {
    let st = wait(r.OpenReadAsync()?)?;
    let rd = DataReader::CreateDataReader(&st.GetInputStreamAt(0)?)?;
    let n = wait(windows::core::Interface::cast::<windows_future::IAsyncOperation<u32>>(&rd.LoadAsync(st.Size()?.min(8_000_000) as u32)?)?)?;
    let mut b = vec![0u8; n as usize];
    rd.ReadBytes(&mut b)?;
    let _ = st.Close();
    Ok(b)
}
fn encode_picture(b: &[u8]) -> String {
    // Some players report a list like "image/jpeg,image/jpg" as the type, so go by the bytes.
    let kind = match b[0] { 0x89 => "png", 0xFF => "jpeg", b'G' => "gif", b'R' => "webp", _ => "bmp" };
    format!("data:image/{kind};base64,{}", common::base64(b, false))
}

pub fn read() -> Option<Song> {
    media(|m| {
        let now = Instant::now();
        if CHANGED.swap(false, SeqCst) || m.next.is_none_or(|t| now >= t) {
            let props = PROPS_CHANGED.swap(false, SeqCst);
            let r = m.ask(props);
            let rest = match &r {
                Ok(Some(_)) if !m.art.is_empty() && !m.waiting_art() => 5000,
                Ok(Some(_)) => 700,
                Ok(None) => 1000,
                Err(_) => 500,
            };
            m.song = r.unwrap_or_else(|e| { log(&format!("media: {e}")); None }); // a player closing right now must not hide the mixer
            m.at = Some(Instant::now());
            m.next = Some(now + Duration::from_millis(rest));
        }
        let mut s = m.song.clone()?;
        if s.playing { s.pos = round((s.pos + m.at?.elapsed().as_secs_f64() * s.rate).min(s.dur)); }
        Some(s)
    })
}
pub fn refresh() { soon_props(); }
pub fn art() -> (String, String) { media(|m| (m.art_key(), m.art.clone())) }

pub fn command(cmd: &str, to: Option<f64>) -> bool {
    let r = (|| -> Result<bool> {
        let Some(s) = media(|m| m.pick())? else { return Ok(false) };
        wait(match cmd {
            "toggle" => s.TryTogglePlayPauseAsync()?,
            "next" => s.TrySkipNextAsync()?,
            "prev" => s.TrySkipPreviousAsync()?,
            "shuffle" => s.TryChangeShuffleActiveAsync(!s.GetPlaybackInfo()?.IsShuffleActive().and_then(|r| r.Value()).unwrap_or(false))?,
            "repeat" => s.TryChangeAutoRepeatModeAsync(match repeat(&s) { Repeat::None => Repeat::List, Repeat::List => Repeat::Track, _ => Repeat::None })?,
            "seek" => match to { Some(t) => s.TryChangePlaybackPositionAsync(s.GetTimelineProperties()?.StartTime()?.duration + (t.max(0.0) * 1e7) as i64)?, None => return Ok(false) },
            _ => return Ok(false),
        })
    })();
    soon_props(); // show the result right away
    r.unwrap_or_else(|e| { log(&format!("media {cmd}: {e}")); false })
}
