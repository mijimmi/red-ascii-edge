//! Volume, mute and level of every app that has sound, and the choice of output device.
use crate::log;
use serde::Serialize;
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use windows::core::{interface, Interface, HRESULT, HSTRING, IUnknown, GUID, PCWSTR};
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Media::Audio::{Endpoints::*, *};
use windows::Win32::System::Com::{StructuredStorage::PropVariantToStringAlloc, *};

const SCAN: Duration = Duration::from_millis(2500); // finding apps is slow
const VOLUMES: Duration = Duration::from_millis(300); // asking for a volume wakes the Windows audio service; reading a level does not

// Windows has no public call for changing the default output. This is the internal one its own sound settings use.
const POLICY_CONFIG: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);
#[interface("F8679F50-850A-41CF-9C72-430F290290C8")]
unsafe trait IPolicyConfig: IUnknown {
    unsafe fn a(&self) -> HRESULT; unsafe fn b(&self) -> HRESULT; unsafe fn c(&self) -> HRESULT; unsafe fn d(&self) -> HRESULT; unsafe fn e(&self) -> HRESULT;
    unsafe fn f(&self) -> HRESULT; unsafe fn g(&self) -> HRESULT; unsafe fn h(&self) -> HRESULT; unsafe fn i(&self) -> HRESULT; unsafe fn j(&self) -> HRESULT;
    unsafe fn set_default_endpoint(&self, id: PCWSTR, role: i32) -> HRESULT;
}

#[derive(Serialize, Clone, Default)]
pub struct Level { v: f64, m: bool, p: f64 }
#[derive(Serialize, Clone)]
pub struct App { id: String, name: String, #[serde(flatten)] level: Level, active: bool }
#[derive(Serialize)]
pub struct Mix { device: String, master: Option<Level>, apps: Vec<App> }
#[derive(Serialize)]
pub struct Output { id: String, name: String, on: bool }

struct Group { app: App, ok: bool, volumes: Vec<ISimpleAudioVolume>, meters: Vec<IAudioMeterInformation> }
struct Master { volume: IAudioEndpointVolume, meter: IAudioMeterInformation, level: Level }
#[derive(Default)]
struct Mixer {
    master: Option<Master>, device: String, groups: Vec<Group>,
    known: HashMap<u32, (String, String)>, // who each process is; looked up once while it has sound
    names: HashMap<String, String>,
    scanned: Option<Instant>, volumes_read: Option<Instant>,
}
unsafe impl Send for Mixer {} // these objects may be used from any thread; the lock lets one in at a time
static MIXER: Mutex<Option<Mixer>> = Mutex::new(None);
fn mixer<R>(f: impl FnOnce(&mut Mixer) -> R) -> R { f(MIXER.lock().unwrap_or_else(|e| e.into_inner()).get_or_insert_default()) }

fn round(f: f32) -> f64 { (f as f64 * 1000.0).round() / 1000.0 }
fn due(last: Option<Instant>, every: Duration) -> bool { last.is_none_or(|t| t.elapsed() >= every) }
fn devices() -> windows::core::Result<IMMDeviceEnumerator> { unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) } }
unsafe fn text(p: windows::core::PWSTR) -> String { let s = p.to_string().unwrap_or_default(); CoTaskMemFree(Some(p.0 as *const _)); s }
fn friendly_name(d: &IMMDevice) -> String {
    const NAME: PROPERTYKEY = PROPERTYKEY { fmtid: GUID::from_u128(0xA45C254E_DF1C_4EFD_8020_67D146A850E0), pid: 14 };
    unsafe { d.OpenPropertyStore(STGM_READ).and_then(|s| s.GetValue(&NAME)).and_then(|v| PropVariantToStringAlloc(&v)).map(|p| text(p)).unwrap_or_default() }
}
fn active(en: &IMMDeviceEnumerator) -> Vec<IMMDevice> {
    unsafe {
        let Ok(all) = en.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else { return vec![] };
        (0..all.GetCount().unwrap_or(0)).filter_map(|i| all.Item(i).ok()).collect()
    }
}
fn id_of(d: &IMMDevice) -> String { unsafe { d.GetId().map(|p| text(p)).unwrap_or_default() } }
fn default_id(en: &IMMDeviceEnumerator, role: ERole) -> Option<String> { unsafe { en.GetDefaultAudioEndpoint(eRender, role).ok().map(|d| id_of(&d)) } }

impl Mixer {
    fn who(&mut self, pid: u32) -> Option<(String, String)> {
        let exe = crate::process::name(pid)?;
        if exe.eq_ignore_ascii_case("steamwebhelper") { return Some(("steam".into(), "Steam".into())); }
        let id = exe.to_lowercase();
        let name = match id.as_str() {
            "robloxplayerbeta" => "Roblox".into(), "robloxstudiobeta" => "Roblox Studio".into(),
            "wallpaper32" | "wallpaper64" => "Wallpaper Engine".into(), "qtwebengineprocess" => "QtWebEngine".into(),
            _ => self.names.entry(id.clone()).or_insert_with(|| {
                let d = crate::process::path(pid).and_then(|p| crate::process::description(&p)).unwrap_or_default();
                if d.trim().is_empty() || d.encode_utf16().count() > 28 { exe } else { d.trim().into() }
            }).clone(),
        };
        Some((id, name))
    }
    fn scan(&mut self) -> windows::core::Result<()> {
        if !due(self.scanned, SCAN) { return Ok(()); }
        self.scanned = Some(Instant::now());
        self.volumes_read = None;
        let en = devices()?;
        unsafe {
            (self.master, self.device) = match en.GetDefaultAudioEndpoint(eRender, eMultimedia) {
                Ok(d) => (Some(Master { volume: d.Activate(CLSCTX_ALL, None)?, meter: d.Activate(CLSCTX_ALL, None)?, level: Level::default() }), friendly_name(&d)),
                Err(_) => (None, String::new()),
            };
            let (mut found, mut still) = (Vec::<Group>::new(), HashMap::new());
            for d in active(&en) {
                let Ok(list) = d.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None).and_then(|m| m.GetSessionEnumerator()) else { continue }; // unplugged meanwhile
                for i in 0..list.GetCount().unwrap_or(0) {
                    let Ok(c) = list.GetSession(i).and_then(|c| c.cast::<IAudioSessionControl2>()) else { continue };
                    let Ok(state) = c.GetState() else { continue };
                    if state == AudioSessionStateExpired { continue; }
                    let (id, name) = if c.IsSystemSoundsSession().0 == 0 { ("system".into(), "System sounds".into()) } else {
                        let pid = c.GetProcessId().unwrap_or(0);
                        let Some(w) = still.get(&pid).or(self.known.get(&pid)).cloned().or_else(|| self.who(pid)) else { continue }; // already gone
                        still.insert(pid, w.clone());
                        w
                    };
                    let (Ok(volume), Ok(meter)) = (c.cast(), c.cast()) else { continue };
                    let at = found.iter().position(|g| g.app.id == id).unwrap_or_else(|| {
                        found.push(Group { app: App { id, name, level: Level::default(), active: false }, ok: true, volumes: vec![], meters: vec![] });
                        found.len() - 1
                    });
                    found[at].app.active |= state == AudioSessionStateActive;
                    found[at].volumes.push(volume);
                    found[at].meters.push(meter);
                }
            }
            found.sort_by_cached_key(|g| (g.app.id == "system", g.app.name.to_uppercase()));
            (self.known, self.groups) = (still, found);
        }
        Ok(())
    }
    fn levels(&mut self) {
        let volumes = due(self.volumes_read, VOLUMES);
        if volumes { self.volumes_read = Some(Instant::now()); }
        unsafe {
            if let Some(m) = &mut self.master {
                if volumes { m.level.v = round(m.volume.GetMasterVolumeLevelScalar().unwrap_or(0.0)); m.level.m = m.volume.GetMute().is_ok_and(|b| b.as_bool()); }
                m.level.p = round(m.meter.GetPeakValue().unwrap_or(0.0));
            }
            for g in &mut self.groups {
                if volumes {
                    let (mut v, mut mute) = (0f32, true);
                    g.ok = g.volumes.iter().all(|s| match (s.GetMasterVolume(), s.GetMute()) { (Ok(x), Ok(b)) => { v = v.max(x); mute &= b.as_bool(); true } _ => false });
                    (g.app.level.v, g.app.level.m) = (round(v), mute);
                }
                g.app.level.p = round(g.meters.iter().map(|s| s.GetPeakValue().unwrap_or(0.0)).fold(0.0, f32::max));
            }
        }
    }
}

pub fn read() -> Mix {
    mixer(|m| {
        if let Err(e) = m.scan() { log(&format!("mixer: {e}")); }
        m.levels();
        Mix { device: m.device.clone(), master: m.master.as_ref().map(|m| m.level.clone()), apps: m.groups.iter().filter(|g| g.ok).map(|g| g.app.clone()).collect() }
    })
}
pub fn set(id: &str, v: Option<f32>, mute: Option<bool>) -> bool {
    let (v, me) = (v.map(|v| v.clamp(0.0, 1.0)), GUID::zeroed());
    mixer(|m| unsafe {
        let _ = m.scan();
        m.volumes_read = None;
        if id == "master" {
            let Some(m) = &m.master else { return false };
            return v.is_none_or(|v| m.volume.SetMasterVolumeLevelScalar(v, &me).is_ok()) & mute.is_none_or(|b| m.volume.SetMute(b, &me).is_ok());
        }
        let Some(g) = m.groups.iter().find(|g| g.app.id == id) else { return false };
        for s in &g.volumes {
            if let Some(v) = v { let _ = s.SetMasterVolume(v, &me); }
            if let Some(b) = mute { let _ = s.SetMute(b, &me); }
        }
        true
    })
}

pub fn outputs() -> Vec<Output> {
    let Ok(en) = devices() else { return vec![] };
    let now = default_id(&en, eMultimedia);
    let mut all: Vec<Output> = active(&en).iter().map(|d| { let id = id_of(d); Output { on: Some(&id) == now.as_ref(), name: friendly_name(d), id } }).collect();
    all.sort_by_cached_key(|o| o.name.to_uppercase());
    all
}
pub fn choose(id: &str) -> bool {
    mixer(|m| {
        let Ok(en) = devices() else { return false };
        if !active(&en).iter().any(|d| id_of(d) == id) { return false; }
        // Calls move along only if they were on the same output; a separate device chosen for calls is left alone.
        let calls = default_id(&en, eCommunications) == default_id(&en, eMultimedia);
        let to = HSTRING::from(id);
        match unsafe { CoCreateInstance::<_, IPolicyConfig>(&POLICY_CONFIG, None, CLSCTX_ALL) } {
            Ok(pc) => for role in 0..if calls { 3 } else { 2 } {
                let r = unsafe { pc.set_default_endpoint(PCWSTR(to.as_ptr()), role) };
                if r.is_err() { log(&format!("output role {role}: {r}")); }
            },
            Err(e) => log(&format!("output: {e}")),
        }
        m.scanned = None;
        default_id(&en, eMultimedia).as_deref() == Some(id)
    })
}
