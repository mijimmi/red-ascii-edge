use std::ffi::c_void;
use std::fs;
use std::path::{Path, PathBuf};
use std::ptr::{null, null_mut};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use windows::core::{PCSTR, PCWSTR};
use windows::Win32::Foundation::{CloseHandle, HANDLE, INVALID_HANDLE_VALUE};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_GENERIC_READ, FILE_GENERIC_WRITE,
    FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::SW_SHOW;

const WOOTING_VID: u16 = 0x31E3;
const USAGE_PAGE_V2: u16 = 0x1337;
const USAGE_PAGE_V3: u16 = 0xFF55;

// Verified Wooting HID feature commands (NEVER include 0x02 bootloader / 0x15 keys_off / 0x19 soft_reset)
const CMD_VERSION: u8 = 0x01;
const CMD_PROFILE_COUNT: u8 = 0x09;
const CMD_ACTIVE_PROFILE: u8 = 0x0B;
const CMD_ACTIVATE_PROFILE: u8 = 0x17;
const CMD_RESET_ALL_RGB: u8 = 0x20;
const CMD_COLOR_INIT: u8 = 0x21;
const CMD_RGB_COLORS_1: u8 = 0x23;
const CMD_RGB_COLORS_2: u8 = 0x24;
const CMD_PROFILE_RELOAD: u8 = 0x26;
const CMD_KEYBOARD_PROFILE: u8 = 0x27;
const CMD_RGB_CORE: u8 = 0x32;
const CMD_PROFILE_META: u8 = 0x37;

// Verified Wooting HID output commands
const OUT_RAW_COLORS: u8 = 0x0B;
const OUT_SET_KEYBOARD_BASE: u8 = 0x11;

const RGB_ROWS: usize = 6;
const RGB_COLS: usize = 21;

const ACT_HIGHRES_BASE: u32 = 16384;
const ACT_HIGHRES_PER_MM: f32 = 4096.0;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Guid {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

#[repr(C)]
struct SpDeviceInterfaceData {
    cb_size: u32,
    interface_class_guid: Guid,
    flags: u32,
    reserved: usize,
}

#[repr(C)]
struct HiddAttributes {
    size: u32,
    vendor_id: u16,
    product_id: u16,
    version_number: u16,
}

#[repr(C)]
#[derive(Default)]
struct HidpCaps {
    usage: u16,
    usage_page: u16,
    input_report_byte_length: u16,
    output_report_byte_length: u16,
    feature_report_byte_length: u16,
    reserved: [u16; 17],
    number_link_collection_nodes: u16,
    number_input_button_caps: u16,
    number_input_value_caps: u16,
    number_input_data_indices: u16,
    number_output_button_caps: u16,
    number_output_value_caps: u16,
    number_output_data_indices: u16,
    number_feature_button_caps: u16,
    number_feature_value_caps: u16,
    number_feature_data_indices: u16,
}

#[link(name = "kernel32")]
extern "system" {
    fn ReadFile(
        h_file: HANDLE,
        lp_buffer: *mut u8,
        n_number_of_bytes_to_read: u32,
        lp_number_of_bytes_read: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;
    fn WriteFile(
        h_file: HANDLE,
        lp_buffer: *const u8,
        n_number_of_bytes_to_write: u32,
        lp_number_of_bytes_written: *mut u32,
        lp_overlapped: *mut c_void,
    ) -> i32;
}

struct DynHid {
    get_hid_guid: unsafe extern "system" fn(*mut Guid),
    get_attributes: unsafe extern "system" fn(HANDLE, *mut HiddAttributes) -> i32,
    get_preparsed_data: unsafe extern "system" fn(HANDLE, *mut *mut c_void) -> i32,
    free_preparsed_data: unsafe extern "system" fn(*mut c_void) -> i32,
    get_caps: unsafe extern "system" fn(*mut c_void, *mut HidpCaps) -> i32,
    set_feature: unsafe extern "system" fn(HANDLE, *const u8, u32) -> i32,
    get_product_string: unsafe extern "system" fn(HANDLE, *mut u16, u32) -> i32,
    get_class_devs: unsafe extern "system" fn(*const Guid, *const u16, *mut c_void, u32) -> *mut c_void,
    enum_interfaces: unsafe extern "system" fn(*mut c_void, *mut c_void, *const Guid, u32, *mut SpDeviceInterfaceData) -> i32,
    get_interface_detail: unsafe extern "system" fn(*mut c_void, *mut SpDeviceInterfaceData, *mut u8, u32, *mut u32, *mut c_void) -> i32,
    destroy_dev_list: unsafe extern "system" fn(*mut c_void) -> i32,
}

static DYN_HID: OnceLock<Option<DynHid>> = OnceLock::new();

fn hid_api() -> Option<&'static DynHid> {
    DYN_HID
        .get_or_init(|| unsafe {
            let h_hid = LoadLibraryW(PCWSTR(wide("hid.dll").as_ptr())).ok()?;
            let h_sup = LoadLibraryW(PCWSTR(wide("setupapi.dll").as_ptr())).ok()?;
            macro_rules! sym {
                ($mod:expr, $name:literal) => {
                    std::mem::transmute(GetProcAddress($mod, PCSTR(concat!($name, "\0").as_ptr()))?)
                };
            }
            Some(DynHid {
                get_hid_guid: sym!(h_hid, "HidD_GetHidGuid"),
                get_attributes: sym!(h_hid, "HidD_GetAttributes"),
                get_preparsed_data: sym!(h_hid, "HidD_GetPreparsedData"),
                free_preparsed_data: sym!(h_hid, "HidD_FreePreparsedData"),
                get_caps: sym!(h_hid, "HidP_GetCaps"),
                set_feature: sym!(h_hid, "HidD_SetFeature"),
                get_product_string: sym!(h_hid, "HidD_GetProductString"),
                get_class_devs: sym!(h_sup, "SetupDiGetClassDevsW"),
                enum_interfaces: sym!(h_sup, "SetupDiEnumDeviceInterfaces"),
                get_interface_detail: sym!(h_sup, "SetupDiGetDeviceInterfaceDetailW"),
                destroy_dev_list: sym!(h_sup, "SetupDiDestroyDeviceInfoList"),
            })
        })
        .as_ref()
}

#[derive(Clone, Debug, Serialize)]
pub struct ActuationInfo {
    pub actuation_mm: f32,
    pub rapid_trigger: bool,
    pub rt_sensitivity_mm: f32,
    pub continuous_rt: bool,
    pub tachyon: bool,
    pub high_res: bool,
}

impl Default for ActuationInfo {
    fn default() -> Self {
        Self {
            actuation_mm: 1.0,
            rapid_trigger: false,
            rt_sensitivity_mm: 0.4,
            continuous_rt: false,
            tachyon: false,
            high_res: false,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct OnboardRgbInfo {
    pub effect: String,
    pub theme: String,
    pub brightness: u8,
    pub accent: String,
    pub palette: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Clone, Debug, Serialize)]
pub struct WootingProfile {
    pub slot: u8,
    pub name: String,
    pub color: String,
    pub active: bool,
    pub actuation: Option<ActuationInfo>,
    pub onboard_rgb: Option<OnboardRgbInfo>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RgbPrefs {
    pub mode: String,         // profile | crimson | solid | heatmap | gradient | stealth | custom
    pub primary: String,      // #RRGGBB
    pub secondary: String,    // #RRGGBB
    pub brightness: u8,       // 0..100
    #[serde(default)]
    pub painted: Vec<PaintedKey>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PaintedKey {
    pub row: u8,
    pub col: u8,
    pub color: String,
}

impl Default for RgbPrefs {
    fn default() -> Self {
        Self {
            mode: "profile".to_string(),
            primary: "#ff2a20".to_string(),
            secondary: "#fff0ea".to_string(),
            brightness: 100,
            painted: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct WootingState {
    pub connected: bool,
    pub model: String,
    pub firmware: String,
    pub pid: String,
    pub active_slot: u8,
    pub profile_count: u8,
    pub profiles: Vec<WootingProfile>,
    pub actuation: ActuationInfo,
    pub rgb: RgbPrefs,
}

#[derive(Deserialize)]
pub struct WootingActionBody {
    #[serde(rename = "type")]
    pub action_type: Option<String>,
    pub slot: Option<u8>,
    pub mode: Option<String>,
    pub primary: Option<String>,
    pub secondary: Option<String>,
    pub brightness: Option<u8>,
    pub row: Option<u8>,
    pub col: Option<u8>,
    pub color: Option<String>,
    pub zone: Option<String>,
    // Actuation & Rapid Trigger fields
    pub actuation_mm: Option<f32>,
    pub rapid_trigger: Option<bool>,
    pub rt_sensitivity_mm: Option<f32>,
    pub continuous_rt: Option<bool>,
    pub tachyon: Option<bool>,
}

struct DeviceHandle {
    handle: HANDLE,
    v3: bool,
    in_len: usize,
    out_len: usize,
    feat_len: usize,
    model: String,
    pid: u16,
}

impl Drop for DeviceHandle {
    fn drop(&mut self) {
        if self.handle != INVALID_HANDLE_VALUE && !self.handle.0.is_null() {
            unsafe {
                let _ = CloseHandle(self.handle);
            }
        }
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn open_wooting_hid() -> Option<DeviceHandle> {
    let api = hid_api()?;
    unsafe {
        let mut guid = Guid::default();
        (api.get_hid_guid)(&mut guid);
        let set = (api.get_class_devs)(&guid, null(), null_mut(), 0x12);
        if set.is_null() || set == INVALID_HANDLE_VALUE.0 {
            return None;
        }

        let mut idx = 0u32;
        let mut found_v3: Option<DeviceHandle> = None;
        let mut found_v2: Option<DeviceHandle> = None;

        loop {
            let mut data = SpDeviceInterfaceData {
                cb_size: std::mem::size_of::<SpDeviceInterfaceData>() as u32,
                interface_class_guid: Guid::default(),
                flags: 0,
                reserved: 0,
            };
            if (api.enum_interfaces)(set, null_mut(), &guid, idx, &mut data) == 0 {
                break;
            }
            idx += 1;

            let mut req = 0u32;
            (api.get_interface_detail)(set, &mut data, null_mut(), 0, &mut req, null_mut());
            if req < 8 {
                continue;
            }
            let mut detail = vec![0u8; req as usize];
            let cb_size: u32 = if std::mem::size_of::<usize>() == 8 { 8 } else { 6 };
            detail[0..4].copy_from_slice(&cb_size.to_le_bytes());

            if (api.get_interface_detail)(
                set,
                &mut data,
                detail.as_mut_ptr(),
                req,
                &mut req,
                null_mut(),
            ) == 0
            {
                continue;
            }

            let path_u16: Vec<u16> = detail[4..]
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|&v| v != 0)
                .collect();
            let path_str = String::from_utf16_lossy(&path_u16);
            if !path_str.to_ascii_lowercase().contains("vid_31e3") {
                continue;
            }

            let mut zpath = path_u16;
            zpath.push(0);
            let Ok(h) = CreateFileW(
                PCWSTR(zpath.as_ptr()),
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            ) else {
                continue;
            };
            if h == INVALID_HANDLE_VALUE {
                continue;
            }

            let mut attr = HiddAttributes {
                size: std::mem::size_of::<HiddAttributes>() as u32,
                vendor_id: 0,
                product_id: 0,
                version_number: 0,
            };
            if (api.get_attributes)(h, &mut attr) == 0 || attr.vendor_id != WOOTING_VID {
                let _ = CloseHandle(h);
                continue;
            }

            let mut ppd: *mut c_void = null_mut();
            if (api.get_preparsed_data)(h, &mut ppd) == 0 || ppd.is_null() {
                let _ = CloseHandle(h);
                continue;
            }
            let mut caps = HidpCaps::default();
            let cap_ok = (api.get_caps)(ppd, &mut caps) >= 0;
            (api.free_preparsed_data)(ppd);
            if !cap_ok {
                let _ = CloseHandle(h);
                continue;
            }

            if caps.usage_page == USAGE_PAGE_V3 || caps.usage_page == USAGE_PAGE_V2 {
                let mut pbuf = [0u16; 128];
                let model = if (api.get_product_string)(h, pbuf.as_mut_ptr(), (pbuf.len() * 2) as u32) != 0 {
                    let end = pbuf.iter().position(|&c| c == 0).unwrap_or(pbuf.len());
                    String::from_utf16_lossy(&pbuf[..end])
                } else {
                    "Wooting 80HE".to_string()
                };
                let dev = DeviceHandle {
                    handle: h,
                    v3: caps.usage_page == USAGE_PAGE_V3,
                    in_len: caps.input_report_byte_length as usize,
                    out_len: caps.output_report_byte_length as usize,
                    feat_len: (caps.feature_report_byte_length as usize).max(8),
                    model,
                    pid: attr.product_id,
                };
                if dev.v3 {
                    found_v3 = Some(dev);
                    break;
                } else if found_v2.is_none() {
                    found_v2 = Some(dev);
                }
            } else {
                let _ = CloseHandle(h);
            }
        }

        (api.destroy_dev_list)(set);
        found_v3.or(found_v2)
    }
}

impl DeviceHandle {
    /// Send a verified Wooting feature command and read the matching reply, skipping
    /// any unsolicited periodic reports (e.g. 0x4A / 0x49) sitting in the HID queue.
    fn send_cmd(&self, cmd: u8, p4: u8, p5: u8, p6: u8, p7: u8) -> Option<Vec<u8>> {
        let api = hid_api()?;
        let magic = if self.v3 { 0xD1u8 } else { 0xD0u8 };
        let mut pkt = vec![0u8; self.feat_len];
        pkt[0] = if self.v3 { 1 } else { 0 };
        pkt[1] = magic;
        pkt[2] = 0xDA;
        pkt[3] = cmd;
        pkt[4] = p4;
        pkt[5] = p5;
        pkt[6] = p6;
        pkt[7] = p7;

        let ok = unsafe { (api.set_feature)(self.handle, pkt.as_ptr(), pkt.len() as u32) != 0 };
        if !ok {
            return None;
        }
        let mut resp = vec![0u8; self.in_len.max(64)];
        for _ in 0..14 {
            let mut read_bytes = 0u32;
            let rok = unsafe {
                ReadFile(
                    self.handle,
                    resp.as_mut_ptr(),
                    resp.len() as u32,
                    &mut read_bytes,
                    null_mut(),
                ) != 0
            };
            if !rok || (read_bytes as usize) < 6 {
                return None;
            }
            if resp[1] == magic && resp[2] == 0xDA && resp[3] == cmd {
                resp.truncate(read_bytes as usize);
                return Some(resp);
            }
        }
        None
    }

    /// Extract the length-prefixed payload from a verified `send_cmd` reply.
    fn reply_payload<'a>(&self, resp: &'a [u8]) -> Option<&'a [u8]> {
        if resp.len() < 6 || resp[4] != 0x88 {
            return None;
        }
        if self.v3 {
            if resp.len() < 7 {
                return None;
            }
            let len = (resp[5] as usize) | ((resp[6] as usize) << 8);
            if 7 + len <= resp.len() {
                return Some(&resp[7..7 + len]);
            }
            None
        } else {
            let len = resp[5] as usize;
            if 6 + len <= resp.len() {
                return Some(&resp[6..6 + len]);
            }
            None
        }
    }

    /// Write an ARM `0x11` (SetKeyboardProfile) base block to the given slot.
    fn write_keyboard_base(&self, slot: u8, save: bool, body: &[u8]) -> bool {
        if !self.v3 || body.len() > 56 {
            return false;
        }
        let len = self.out_len.max(64);
        let mut report = vec![0u8; len];
        report[0] = if body.len() <= 26 { 1 } else { 2 };
        report[1] = 0xD1;
        report[2] = 0xDA;
        report[3] = OUT_SET_KEYBOARD_BASE;
        report[4] = (if save { 1 } else { 0 }) | ((slot & 0x1F) << 1);
        report[5] = (body.len() & 0xFF) as u8;
        report[6] = ((body.len() >> 8) & 0xFF) as u8;
        report[7..7 + body.len()].copy_from_slice(body);

        let mut written = 0u32;
        unsafe {
            WriteFile(
                self.handle,
                report.as_ptr(),
                report.len() as u32,
                &mut written,
                null_mut(),
            ) != 0
                && written as usize == report.len()
        }
    }

    fn write_rgb_matrix(&self, matrix: &[[u16; RGB_COLS]; RGB_ROWS]) -> bool {
        let _ = self.send_cmd(CMD_COLOR_INIT, 0, 0, 0, 0);

        let len = self.out_len.max(if self.v3 { 2047 } else { 257 });
        let mut report = vec![0u8; len];
        report[0] = if self.v3 { 5 } else { 0 };
        report[1] = if self.v3 { 0xD1 } else { 0xD0 };
        report[2] = 0xDA;
        report[3] = OUT_RAW_COLORS;

        let mut offset = 4usize;
        for row in matrix {
            for &val in row {
                if offset + 2 <= report.len() {
                    let le = val.to_le_bytes();
                    report[offset] = le[0];
                    report[offset + 1] = le[1];
                    offset += 2;
                }
            }
        }

        let mut written = 0u32;
        unsafe {
            WriteFile(
                self.handle,
                report.as_ptr(),
                report.len() as u32,
                &mut written,
                null_mut(),
            ) != 0
                && written as usize == report.len()
        }
    }
}

// =========================================================
// PROTOBUF CODEC (FIELD-PRESERVING READ / PATCH / WRITE)
// =========================================================

fn read_varint(buf: &[u8], pos: &mut usize) -> Option<u32> {
    let mut val = 0u32;
    let mut shift = 0u32;
    while *pos < buf.len() && shift < 32 {
        let b = buf[*pos];
        *pos += 1;
        val |= ((b & 0x7F) as u32) << shift;
        if b & 0x80 == 0 {
            return Some(val);
        }
        shift += 7;
    }
    None
}

fn push_varint(out: &mut Vec<u8>, mut val: u32) {
    loop {
        let mut byte = (val & 0x7F) as u8;
        val >>= 7;
        if val != 0 {
            byte |= 0x80;
        }
        out.push(byte);
        if val == 0 {
            break;
        }
    }
}

struct ProtoSpan<'a> {
    field: u32,
    raw: &'a [u8],
    varint: Option<u32>,
    bytes: Option<&'a [u8]>,
}

fn parse_proto_spans(buf: &[u8]) -> Option<Vec<ProtoSpan<'_>>> {
    let mut spans = Vec::new();
    let mut pos = 0usize;
    while pos < buf.len() {
        let start = pos;
        let tag = read_varint(buf, &mut pos)?;
        let field = tag >> 3;
        let wire = tag & 7;
        if field == 0 {
            return None;
        }
        match wire {
            0 => {
                let v = read_varint(buf, &mut pos)?;
                spans.push(ProtoSpan {
                    field,
                    raw: &buf[start..pos],
                    varint: Some(v),
                    bytes: None,
                });
            }
            1 => {
                if pos + 8 > buf.len() {
                    return None;
                }
                pos += 8;
                spans.push(ProtoSpan {
                    field,
                    raw: &buf[start..pos],
                    varint: None,
                    bytes: None,
                });
            }
            2 => {
                let len = read_varint(buf, &mut pos)? as usize;
                if pos + len > buf.len() {
                    return None;
                }
                let b = &buf[pos..pos + len];
                pos += len;
                spans.push(ProtoSpan {
                    field,
                    raw: &buf[start..pos],
                    varint: None,
                    bytes: Some(b),
                });
            }
            5 => {
                if pos + 4 > buf.len() {
                    return None;
                }
                pos += 4;
                spans.push(ProtoSpan {
                    field,
                    raw: &buf[start..pos],
                    varint: None,
                    bytes: None,
                });
            }
            _ => return None,
        }
    }
    Some(spans)
}

/// Replace or append a single varint field in a protobuf message while preserving every
/// other field byte-for-byte in original order.
fn replace_varint_field(msg: &[u8], target_field: u32, val: u32) -> Option<Vec<u8>> {
    let spans = parse_proto_spans(msg)?;
    let mut out = Vec::with_capacity(msg.len() + 6);
    let mut replaced = false;
    for sp in spans {
        if sp.field == target_field {
            if !replaced {
                push_varint(&mut out, target_field << 3);
                push_varint(&mut out, val);
                replaced = true;
            }
        } else {
            out.extend_from_slice(sp.raw);
        }
    }
    if !replaced {
        push_varint(&mut out, target_field << 3);
        push_varint(&mut out, val);
    }
    Some(out)
}

fn replace_bytes_field(msg: &[u8], target_field: u32, data: &[u8]) -> Option<Vec<u8>> {
    let spans = parse_proto_spans(msg)?;
    let mut out = Vec::with_capacity(msg.len() + data.len() + 6);
    let mut replaced = false;
    for sp in spans {
        if sp.field == target_field {
            if !replaced {
                push_varint(&mut out, (target_field << 3) | 2);
                push_varint(&mut out, data.len() as u32);
                out.extend_from_slice(data);
                replaced = true;
            }
        } else {
            out.extend_from_slice(sp.raw);
        }
    }
    if !replaced {
        push_varint(&mut out, (target_field << 3) | 2);
        push_varint(&mut out, data.len() as u32);
        out.extend_from_slice(data);
    }
    Some(out)
}

fn decode_raw_mm(raw: u32) -> (f32, bool) {
    if raw >= ACT_HIGHRES_BASE {
        let mm = ((raw - ACT_HIGHRES_BASE) as f32) / ACT_HIGHRES_PER_MM;
        let rounded = (mm * 20.0).round() / 20.0;
        (rounded.clamp(0.1, 4.0), true)
    } else {
        let mm = (raw as f32) * 4.0 / 255.0;
        let rounded = (mm * 20.0).round() / 20.0;
        (rounded.clamp(0.1, 4.0), false)
    }
}

fn encode_raw_mm(mm: f32, high_res: bool) -> u32 {
    let clamped = mm.clamp(0.1, 4.0);
    if high_res {
        ACT_HIGHRES_BASE + (clamped * ACT_HIGHRES_PER_MM).round() as u32
    } else {
        ((clamped * 255.0 / 4.0).round() as u32).clamp(6, 255)
    }
}

/// Decode `get_keyboard_profile` (0x27) payload into `ActuationInfo`.
fn parse_keyboard_profile(payload: &[u8]) -> Option<ActuationInfo> {
    if payload.is_empty() {
        return None;
    }
    let outer = parse_proto_spans(payload)?;
    let inner_bytes = outer.iter().find(|s| s.field == 1)?.bytes?;
    let fields = parse_proto_spans(inner_bytes)?;

    let find = |f: u32| fields.iter().find(|s| s.field == f).and_then(|s| s.varint);
    let act_raw = find(1)?;
    let (actuation_mm, high_res) = decode_raw_mm(act_raw);
    let rapid_trigger = find(3).unwrap_or(0) != 0;
    let rt_raw = find(4).unwrap_or(if high_res { ACT_HIGHRES_BASE + 1638 } else { 26 });
    let (rt_sensitivity_mm, _) = decode_raw_mm(rt_raw);
    let tachyon = find(5).unwrap_or(0) != 0;
    // Field 7 is strict_actuation_range (0 = continuous RT enabled, 1 = standard strict range)
    let strict_range = find(7).unwrap_or(1) != 0;

    Some(ActuationInfo {
        actuation_mm,
        rapid_trigger,
        rt_sensitivity_mm,
        continuous_rt: !strict_range,
        tachyon,
        high_res,
    })
}

/// Decode RGB565 into `#rrggbb`.
fn decode_rgb565_hex(val: u32) -> String {
    let r5 = (val & 0xF800) >> 8;
    let g6 = (val & 0x07E0) >> 3;
    let b5 = (val & 0x001F) << 3;
    let r = if r5 == 0 { 0 } else { (r5 + 7).min(255) } as u8;
    let g = if g6 == 0 { 0 } else { (g6 + 3).min(255) } as u8;
    let b = if b5 == 0 { 0 } else { (b5 + 7).min(255) } as u8;
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// Wootility built-in Wave/Cycle color theme palettes.
fn wooting_theme_palette(theme_id: u32) -> (&'static str, &'static str, Vec<String>) {
    match theme_id {
        0 => (
            "RAINBOW",
            "#ff3b30",
            vec!["#ff2200", "#ffaa00", "#33ff22", "#00d8ff", "#3355ff", "#cc22ff"]
                .into_iter().map(String::from).collect(),
        ),
        1 => (
            "NAVY",
            "#1e6bff",
            vec!["#0a28a8", "#1c5eff", "#00b8ff", "#5ae8ff"]
                .into_iter().map(String::from).collect(),
        ),
        2 => (
            "INFERNO",
            "#ff4800",
            vec!["#ff1200", "#ff4800", "#ff8400", "#ffbf00", "#ffe640"]
                .into_iter().map(String::from).collect(),
        ),
        3 => (
            "SUMMER",
            "#ff9900",
            vec!["#ff4d00", "#ff9900", "#ffe100", "#45e668"]
                .into_iter().map(String::from).collect(),
        ),
        4 => (
            "HOT",
            "#ff2255",
            vec!["#cc0022", "#ff1e4d", "#ff6622", "#ffbb33"]
                .into_iter().map(String::from).collect(),
        ),
        5 => (
            "BLUE SPEC",
            "#00aaff",
            vec!["#1a2aff", "#0088ff", "#00e5ff", "#88f4ff"]
                .into_iter().map(String::from).collect(),
        ),
        _ => (
            "INFERNO",
            "#ff4800",
            vec!["#ff1200", "#ff5500", "#ff9900", "#ffdd33"]
                .into_iter().map(String::from).collect(),
        ),
    }
}

/// Decode `ColorsProfile` (0x23 or 0x24) payload into 3 rows of `#rrggbb` strings.
fn parse_rgb_color_page(payload: &[u8]) -> Vec<Vec<String>> {
    let mut rows = Vec::new();
    let Some(outer) = parse_proto_spans(payload) else {
        return rows;
    };
    for sp in outer {
        if sp.field != 1 {
            continue;
        }
        let Some(row_bytes) = sp.bytes else { continue };
        let Some(row_spans) = parse_proto_spans(row_bytes) else { continue };
        let mut cols = Vec::new();
        for rsp in row_spans {
            if rsp.field != 1 {
                continue;
            }
            if let Some(v) = rsp.varint {
                cols.push(decode_rgb565_hex(v));
            } else if let Some(packed) = rsp.bytes {
                let mut pos = 0usize;
                while pos < packed.len() {
                    if let Some(v) = read_varint(packed, &mut pos) {
                        cols.push(decode_rgb565_hex(v));
                    } else {
                        break;
                    }
                }
            }
        }
        if !cols.is_empty() {
            rows.push(cols);
        }
    }
    rows
}

/// Decode `RgbProfileCore` (0x32) + color pages (0x23/0x24) into `OnboardRgbInfo`.
fn parse_onboard_rgb(core_payload: &[u8], rows: Vec<Vec<String>>, fallback_color: &str) -> OnboardRgbInfo {
    let mut brightness = 100u8;
    let mut effect = "STATIC".to_string();
    let mut theme = String::new();
    let mut accent = fallback_color.to_string();
    let mut palette: Vec<String> = Vec::new();

    if let Some(outer) = parse_proto_spans(core_payload) {
        if let Some(base_bytes) = outer.iter().find(|s| s.field == 1).and_then(|s| s.bytes) {
            if let Some(b_spans) = parse_proto_spans(base_bytes) {
                if let Some(br_raw) = b_spans.iter().find(|s| s.field == 1).and_then(|s| s.varint) {
                    brightness = ((br_raw.min(255) as f32) * 100.0 / 255.0).round() as u8;
                }
            }
        }
        // Check field 4 (effectsV2: { repeated layers = 1 }) or field 3 (legacy effect)
        let mut layers: Vec<&[u8]> = Vec::new();
        if let Some(eff_v2) = outer.iter().find(|s| s.field == 4).and_then(|s| s.bytes) {
            if let Some(l_spans) = parse_proto_spans(eff_v2) {
                for ls in l_spans {
                    if ls.field == 1 {
                        if let Some(b) = ls.bytes {
                            layers.push(b);
                        }
                    }
                }
            }
        }
        for layer_bytes in layers {
            let Some(l_fields) = parse_proto_spans(layer_bytes) else { continue };
            for lf in l_fields {
                let Some(sub) = lf.bytes else { continue };
                let sub_spans = parse_proto_spans(sub).unwrap_or_default();
                let find_u = |f: u32| sub_spans.iter().find(|s| s.field == f).and_then(|s| s.varint);
                match lf.field {
                    1 => {
                        let cid = find_u(1).unwrap_or(0);
                        let (tname, acc, pal) = wooting_theme_palette(cid);
                        effect = "WAVE".to_string();
                        theme = tname.to_string();
                        accent = acc.to_string();
                        palette = pal;
                        break;
                    }
                    4 => {
                        let cid = find_u(1).unwrap_or(0);
                        let (tname, acc, pal) = wooting_theme_palette(cid);
                        effect = "CYCLE".to_string();
                        theme = tname.to_string();
                        accent = acc.to_string();
                        palette = pal;
                        break;
                    }
                    14 | 15 => {
                        let c1 = decode_rgb565_hex(find_u(1).unwrap_or(0xF800));
                        let c2 = decode_rgb565_hex(find_u(2).unwrap_or(0xFFE0));
                        effect = if lf.field == 14 { "NOISE" } else { "SPIRAL" }.to_string();
                        theme = effect.clone();
                        accent = c1.clone();
                        palette = vec![c1, c2];
                        break;
                    }
                    _ => {}
                }
            }
            if !palette.is_empty() {
                break;
            }
        }
    }

    // If static / custom per-key matrix, pick a vibrant representative accent color from the actual keys!
    if palette.is_empty() && !rows.is_empty() {
        let mut chosen: Option<String> = None;
        for r in &rows {
            for hex in r {
                if hex != "#000000" {
                    chosen = Some(hex.clone());
                    break;
                }
            }
            if chosen.is_some() {
                break;
            }
        }
        if let Some(c) = chosen {
            accent = c;
        }
        theme = "CUSTOM".to_string();
    }

    OnboardRgbInfo {
        effect,
        theme,
        brightness,
        accent,
        palette,
        rows,
    }
}

/// Decode ProfileMetadata (0x37) payload into (name, #RRGGBB color).
fn parse_profile_meta(payload: &[u8]) -> Option<(String, String)> {
    if payload.is_empty() {
        return None;
    }
    let spans = parse_proto_spans(payload)?;
    let name = spans
        .iter()
        .find(|s| s.field == 1)
        .and_then(|s| s.bytes)
        .map(|b| String::from_utf8_lossy(b).to_string())
        .unwrap_or_default();
    if name.is_empty() {
        return None;
    }

    let mut r = 255u8;
    let mut g = 74u8;
    let mut b = 63u8;
    if let Some(sub) = spans.iter().find(|s| s.field == 2).and_then(|s| s.bytes) {
        if let Some(c_spans) = parse_proto_spans(sub) {
            r = c_spans.iter().find(|s| s.field == 1).and_then(|s| s.varint).unwrap_or(0).min(255) as u8;
            g = c_spans.iter().find(|s| s.field == 2).and_then(|s| s.varint).unwrap_or(0).min(255) as u8;
            b = c_spans.iter().find(|s| s.field == 3).and_then(|s| s.varint).unwrap_or(0).min(255) as u8;
        }
    }
    Some((name, format!("#{r:02x}{g:02x}{b:02x}")))
}

fn parse_hex_rgb(hex: &str) -> (u8, u8, u8) {
    let s = hex.trim().trim_start_matches('#');
    if s.len() == 6 {
        let r = u8::from_str_radix(&s[0..2], 16).unwrap_or(255);
        let g = u8::from_str_radix(&s[2..4], 16).unwrap_or(42);
        let b = u8::from_str_radix(&s[4..6], 16).unwrap_or(32);
        return (r, g, b);
    }
    (255, 42, 32)
}

fn scale_rgb(rgb: (u8, u8, u8), bright: u8) -> (u8, u8, u8) {
    let f = (bright.min(100) as f32) / 100.0;
    (
        (rgb.0 as f32 * f).round() as u8,
        (rgb.1 as f32 * f).round() as u8,
        (rgb.2 as f32 * f).round() as u8,
    )
}

fn encode_rgb565(r: u8, g: u8, b: u8) -> u16 {
    (((r & 0xF8) as u16) << 8) | (((g & 0xFC) as u16) << 3) | (((b & 0xF8) as u16) >> 3)
}

fn build_rgb_matrix(prefs: &RgbPrefs) -> [[u16; RGB_COLS]; RGB_ROWS] {
    let mut m = [[0u16; RGB_COLS]; RGB_ROWS];
    let p = scale_rgb(parse_hex_rgb(&prefs.primary), prefs.brightness);
    let s = scale_rgb(parse_hex_rgb(&prefs.secondary), prefs.brightness);
    let p565 = encode_rgb565(p.0, p.1, p.2);
    let s565 = encode_rgb565(s.0, s.1, s.2);

    match prefs.mode.as_str() {
        "stealth" => {}
        "solid" => {
            for r in 0..RGB_ROWS {
                for c in 0..RGB_COLS {
                    m[r][c] = p565;
                }
            }
        }
        "crimson" => {
            let base = scale_rgb((215, 22, 16), prefs.brightness);
            let hi = scale_rgb((255, 232, 224), prefs.brightness);
            let bar = scale_rgb((255, 58, 46), prefs.brightness);
            let b565 = encode_rgb565(base.0, base.1, base.2);
            let h565 = encode_rgb565(hi.0, hi.1, hi.2);
            let bar565 = encode_rgb565(bar.0, bar.1, bar.2);
            for r in 0..RGB_ROWS {
                for c in 0..RGB_COLS {
                    m[r][c] = b565;
                }
            }
            for &(r, c) in &[
                (0, 0),
                (2, 2),
                (3, 1), (3, 2), (3, 3),
                (3, 13),
                (4, 15), (5, 14), (5, 15), (5, 16),
            ] {
                m[r][c] = h565;
            }
            for c in 14..RGB_COLS {
                m[0][c] = bar565;
            }
        }
        "heatmap" => {
            let dim = scale_rgb((70, 8, 6), prefs.brightness);
            let d565 = encode_rgb565(dim.0, dim.1, dim.2);
            for r in 0..RGB_ROWS {
                for c in 0..RGB_COLS {
                    m[r][c] = d565;
                }
            }
            for &(r, c) in &[
                (0, 0),
                (1, 1), (1, 2), (1, 3), (1, 4), (1, 5),
                (2, 1), (2, 3), (2, 4),
                (3, 4),
                (4, 0), (5, 0), (5, 6),
            ] {
                m[r][c] = s565;
            }
            for &(r, c) in &[(2, 2), (3, 1), (3, 2), (3, 3)] {
                m[r][c] = p565;
            }
        }
        "gradient" => {
            for r in 0..RGB_ROWS {
                for c in 0..RGB_COLS {
                    let t = ((c as f32) / 16.0).clamp(0.0, 1.0);
                    let rr = (p.0 as f32 * (1.0 - t) + s.0 as f32 * t).round() as u8;
                    let gg = (p.1 as f32 * (1.0 - t) + s.1 as f32 * t).round() as u8;
                    let bb = (p.2 as f32 * (1.0 - t) + s.2 as f32 * t).round() as u8;
                    m[r][c] = encode_rgb565(rr, gg, bb);
                }
            }
        }
        "custom" => {
            let dim = scale_rgb((36, 5, 4), prefs.brightness);
            let d565 = encode_rgb565(dim.0, dim.1, dim.2);
            for r in 0..RGB_ROWS {
                for c in 0..RGB_COLS {
                    m[r][c] = d565;
                }
            }
        }
        _ => {}
    }

    for pk in &prefs.painted {
        let r = pk.row as usize;
        let c = pk.col as usize;
        if r < RGB_ROWS && c < RGB_COLS {
            let col = scale_rgb(parse_hex_rgb(&pk.color), prefs.brightness);
            m[r][c] = encode_rgb565(col.0, col.1, col.2);
        }
    }

    m
}

struct Inner {
    state: WootingState,
    prefs_path: PathBuf,
    last_json: String,
    on_change: Option<Box<dyn Fn(String) + Send + Sync>>,
}

pub struct WootingController {
    inner: Mutex<Inner>,
}

fn load_prefs(path: &Path) -> RgbPrefs {
    fs::read_to_string(path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_prefs(path: &Path, prefs: &RgbPrefs) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(prefs) {
        let _ = fs::write(path, json);
    }
}

impl WootingController {
    pub fn new(woot_data_dir: &Path) -> Arc<Self> {
        let prefs_path = woot_data_dir.join("rgb.json");
        let rgb = load_prefs(&prefs_path);
        let ctrl = Arc::new(Self {
            inner: Mutex::new(Inner {
                state: WootingState {
                    connected: false,
                    model: "Wooting 80HE".to_string(),
                    firmware: String::new(),
                    pid: String::new(),
                    active_slot: 0,
                    profile_count: 4,
                    profiles: Vec::new(),
                    actuation: ActuationInfo::default(),
                    rgb,
                },
                prefs_path,
                last_json: String::new(),
                on_change: None,
            }),
        });
        ctrl.refresh();
        ctrl
    }

    pub fn set_on_change<F>(&self, cb: F)
    where
        F: Fn(String) + Send + Sync + 'static,
    {
        let mut inner = self.inner.lock().unwrap();
        inner.on_change = Some(Box::new(cb));
    }

    pub fn snapshot_json(&self) -> String {
        let inner = self.inner.lock().unwrap();
        if !inner.last_json.is_empty() {
            inner.last_json.clone()
        } else {
            "{}".to_string()
        }
    }

    pub fn refresh(&self) {
        let probed = if let Some(dev) = open_wooting_hid() {
            let fw = dev
                .send_cmd(CMD_VERSION, 0, 0, 0, 0)
                .and_then(|r| {
                    let p = dev.reply_payload(&r)?;
                    if p.len() >= 3 {
                        Some(format!("v{}.{}.{}", p[0], p[1], p[2]))
                    } else {
                        None
                    }
                })
                .unwrap_or_default();

            let pcount = dev
                .send_cmd(CMD_PROFILE_COUNT, 0, 0, 0, 0)
                .and_then(|r| {
                    let p = dev.reply_payload(&r)?;
                    if !p.is_empty() {
                        Some(p[0].clamp(1, 8))
                    } else {
                        None
                    }
                })
                .unwrap_or(4);

            let active = dev
                .send_cmd(CMD_ACTIVE_PROFILE, 0, 0, 0, 0)
                .and_then(|r| {
                    let p = dev.reply_payload(&r)?;
                    p.first().copied()
                })
                .unwrap_or(0);

            let mut profiles = Vec::new();
            let mut active_act = ActuationInfo::default();
            for slot in 0..pcount {
                let meta_resp = if dev.v3 {
                    dev.send_cmd(CMD_PROFILE_META, slot, 0, 0, 0)
                } else {
                    dev.send_cmd(CMD_PROFILE_META, 0, 0, 0, slot)
                };
                if let Some(resp) = meta_resp {
                    if let Some(payload) = dev.reply_payload(&resp) {
                        if let Some((name, color)) = parse_profile_meta(payload) {
                            let act = dev
                                .send_cmd(CMD_KEYBOARD_PROFILE, slot, 0, 0, 0)
                                .and_then(|kr| dev.reply_payload(&kr).and_then(parse_keyboard_profile));
                            if slot == active {
                                if let Some(ref a) = act {
                                    active_act = a.clone();
                                }
                            }
                            let core_bytes = dev
                                .send_cmd(CMD_RGB_CORE, slot, 0, 0, 0)
                                .and_then(|r| dev.reply_payload(&r).map(|b| b.to_vec()))
                                .unwrap_or_default();
                            let mut rgb_rows = dev
                                .send_cmd(CMD_RGB_COLORS_1, slot, 0, 0, 0)
                                .and_then(|r| dev.reply_payload(&r).map(parse_rgb_color_page))
                                .unwrap_or_default();
                            let mut p2_rows = dev
                                .send_cmd(CMD_RGB_COLORS_2, slot, 0, 0, 0)
                                .and_then(|r| dev.reply_payload(&r).map(parse_rgb_color_page))
                                .unwrap_or_default();
                            rgb_rows.append(&mut p2_rows);
                            let onboard = parse_onboard_rgb(&core_bytes, rgb_rows, &color);
                            let display_color = onboard.accent.clone();

                            profiles.push(WootingProfile {
                                slot,
                                name,
                                color: display_color,
                                active: slot == active,
                                actuation: act,
                                onboard_rgb: Some(onboard),
                            });
                        }
                    }
                }
            }

            Some((dev.model.clone(), format!("0x{:04X}", dev.pid), fw, pcount, active, profiles, active_act))
        } else {
            None
        };

        let notify = {
            let mut inner = self.inner.lock().unwrap();
            if let Some((model, pid, fw, pcount, active, profiles, active_act)) = probed {
                inner.state.connected = true;
                inner.state.model = model;
                inner.state.pid = pid;
                inner.state.firmware = fw;
                inner.state.profile_count = pcount;
                inner.state.active_slot = active;
                inner.state.profiles = profiles;
                inner.state.actuation = active_act;
            } else {
                inner.state.connected = false;
            }
            let json = serde_json::to_string(&inner.state).unwrap_or_else(|_| "{}".to_string());
            if json != inner.last_json {
                inner.last_json = json.clone();
                Some(json)
            } else {
                None
            }
        };

        if let Some(json) = notify {
            let inner = self.inner.lock().unwrap();
            if let Some(ref cb) = inner.on_change {
                cb(json);
            }
        }
    }

    /// Ultra-lightweight periodic check: sends only a single 8-byte `CMD_ACTIVE_PROFILE`
    /// query and skips full profile/RGB/actuation re-reads unless connection or active slot changed.
    pub fn poll_light(&self) {
        let (was_connected, prev_slot) = {
            let inner = self.inner.lock().unwrap();
            (inner.state.connected, inner.state.active_slot)
        };
        let cur = open_wooting_hid().and_then(|dev| {
            dev.send_cmd(CMD_ACTIVE_PROFILE, 0, 0, 0, 0)
                .and_then(|r| dev.reply_payload(&r)?.first().copied())
        });
        match cur {
            Some(slot) if was_connected && slot == prev_slot => {}
            Some(_) => self.refresh(),
            None if was_connected => self.refresh(),
            None => {}
        }
    }

    pub fn dispatch(&self, act: WootingActionBody) -> String {
        match act.action_type.as_deref().unwrap_or("") {
            "profile" => match act.slot {
                Some(slot) => match self.activate_profile(slot) {
                    Ok(name) => serde_json::json!({ "ok": true, "name": name }).to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                },
                None => r#"{"ok":false,"error":"Missing slot"}"#.to_string(),
            },
            "actuation" => match self.apply_actuation(
                act.actuation_mm,
                act.rapid_trigger,
                act.rt_sensitivity_mm,
                act.continuous_rt,
                act.tachyon,
            ) {
                Ok(info) => serde_json::json!({ "ok": true, "actuation": info }).to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            "rgb" => match self.apply_rgb(act.mode, act.primary, act.secondary, act.brightness) {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            "paint_key" => match (act.row, act.col, act.color) {
                (Some(r), Some(c), Some(col)) => match self.paint_key(r, c, col) {
                    Ok(()) => r#"{"ok":true}"#.to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                },
                _ => r#"{"ok":false,"error":"Missing row/col/color"}"#.to_string(),
            },
            "paint_zone" => match (act.zone.as_deref(), act.color.as_deref()) {
                (Some(z), Some(col)) => match self.paint_zone(z, col) {
                    Ok(()) => r#"{"ok":true}"#.to_string(),
                    Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
                },
                _ => r#"{"ok":false,"error":"Missing zone/color"}"#.to_string(),
            },
            "clear_paint" => match self.clear_paint() {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            "reset_rgb" => match self.reset_rgb_to_profile() {
                Ok(()) => r#"{"ok":true}"#.to_string(),
                Err(e) => serde_json::json!({ "ok": false, "error": e }).to_string(),
            },
            "open_wootility" => {
                let op = wide("open");
                let url = wide("https://wootility.io");
                unsafe {
                    let _ = ShellExecuteW(
                        None,
                        PCWSTR(op.as_ptr()),
                        PCWSTR(url.as_ptr()),
                        PCWSTR::null(),
                        PCWSTR::null(),
                        SW_SHOW,
                    );
                }
                r#"{"ok":true}"#.to_string()
            }
            "refresh" => {
                self.refresh();
                r#"{"ok":true}"#.to_string()
            }
            _ => r#"{"ok":false,"error":"Unknown action"}"#.to_string(),
        }
    }

    fn apply_actuation(
        &self,
        actuation_mm: Option<f32>,
        rapid_trigger: Option<bool>,
        rt_sensitivity_mm: Option<f32>,
        continuous_rt: Option<bool>,
        tachyon: Option<bool>,
    ) -> Result<ActuationInfo, String> {
        let dev = open_wooting_hid().ok_or("Wooting 80HE not connected.")?;
        if !dev.v3 {
            return Err("Actuation write requires ARM 0xFF55 interface.".to_string());
        }

        let slot = dev
            .send_cmd(CMD_ACTIVE_PROFILE, 0, 0, 0, 0)
            .and_then(|r| dev.reply_payload(&r)?.first().copied())
            .unwrap_or(0);

        let resp = dev
            .send_cmd(CMD_KEYBOARD_PROFILE, slot, 0, 0, 0)
            .ok_or("Failed to read keyboard profile.")?;
        let orig_body = dev
            .reply_payload(&resp)
            .ok_or("Empty keyboard profile response.")?
            .to_vec();
        let current = parse_keyboard_profile(&orig_body)
            .ok_or("Unable to decode keyboard profile protobuf.")?;

        let outer = parse_proto_spans(&orig_body).ok_or("Invalid outer protobuf.")?;
        let mut inner = outer
            .iter()
            .find(|s| s.field == 1)
            .and_then(|s| s.bytes)
            .ok_or("Missing KBase protobuf.")?
            .to_vec();

        if let Some(mm) = actuation_mm {
            let raw = encode_raw_mm(mm, current.high_res);
            inner = replace_varint_field(&inner, 1, raw).ok_or("Patch actuation failed.")?;
        }
        if let Some(rt) = rapid_trigger {
            inner = replace_varint_field(&inner, 3, if rt { 1 } else { 0 })
                .ok_or("Patch RT flag failed.")?;
        }
        if let Some(sens) = rt_sensitivity_mm {
            let clamped = if current.high_res { sens.clamp(0.1, 4.0) } else { sens.clamp(0.15, 2.35) };
            let raw = encode_raw_mm(clamped, current.high_res);
            inner = replace_varint_field(&inner, 4, raw).ok_or("Patch RT sens failed.")?;
        }
        if let Some(tach) = tachyon {
            let v = if tach { 1 } else { 0 };
            inner = replace_varint_field(&inner, 5, v).ok_or("Patch Tachyon failed.")?;
            inner = replace_varint_field(&inner, 9, v).ok_or("Patch Tachyon mode failed.")?;
        }
        if let Some(cont) = continuous_rt {
            // Field 7 is strict_actuation_range (inverse of continuous RT)
            inner = replace_varint_field(&inner, 7, if cont { 0 } else { 1 })
                .ok_or("Patch Continuous RT failed.")?;
        }

        let new_body = replace_bytes_field(&orig_body, 1, &inner)
            .ok_or("Failed to re-encode KBase protobuf.")?;

        if !dev.write_keyboard_base(slot, true, &new_body) {
            return Err("HID write to Wooting 80HE failed.".to_string());
        }
        thread::sleep(Duration::from_millis(35));
        // Reload active slot so switches immediately use updated actuation/RT/Tachyon
        let _ = dev.send_cmd(CMD_PROFILE_RELOAD, slot, 0, 0, 0);
        thread::sleep(Duration::from_millis(30));

        // Verify read-back from hardware
        let verify = dev
            .send_cmd(CMD_KEYBOARD_PROFILE, slot, 0, 0, 0)
            .and_then(|r| dev.reply_payload(&r).and_then(parse_keyboard_profile))
            .ok_or("Read-back verification failed.")?;
        drop(dev);

        self.refresh();
        Ok(verify)
    }

    fn activate_profile(&self, slot: u8) -> Result<String, String> {
        let dev = open_wooting_hid().ok_or("Wooting 80HE not connected.")?;
        let _ = dev.send_cmd(CMD_COLOR_INIT, 0, 0, 0, 0);
        if dev.v3 {
            let _ = dev.send_cmd(CMD_ACTIVATE_PROFILE, slot, 0, 0, 0);
            thread::sleep(Duration::from_millis(40));
            let _ = dev.send_cmd(CMD_PROFILE_RELOAD, slot, 0, 0, 0);
        } else {
            let _ = dev.send_cmd(CMD_ACTIVATE_PROFILE, 0, 0, 0, slot);
            thread::sleep(Duration::from_millis(40));
            let _ = dev.send_cmd(CMD_PROFILE_RELOAD, 0, 0, 0, slot);
        }
        {
            let mut inner = self.inner.lock().unwrap();
            inner.state.rgb.mode = "profile".to_string();
            inner.state.rgb.painted.clear();
            save_prefs(&inner.prefs_path, &inner.state.rgb);
        }
        let _ = dev.send_cmd(CMD_RESET_ALL_RGB, 0, 0, 0, 0);
        drop(dev);
        self.refresh();

        let inner = self.inner.lock().unwrap();
        let name = inner
            .state
            .profiles
            .iter()
            .find(|p| p.slot == slot)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| format!("Profile {}", slot + 1));
        Ok(name)
    }

    fn reset_rgb_to_profile(&self) -> Result<(), String> {
        let dev = open_wooting_hid().ok_or("Wooting 80HE not connected.")?;
        let _ = dev.send_cmd(CMD_RESET_ALL_RGB, 0, 0, 0, 0);
        drop(dev);
        {
            let mut inner = self.inner.lock().unwrap();
            inner.state.rgb.mode = "profile".to_string();
            inner.state.rgb.painted.clear();
            save_prefs(&inner.prefs_path, &inner.state.rgb);
        }
        self.refresh();
        Ok(())
    }

    fn apply_rgb(
        &self,
        mode: Option<String>,
        primary: Option<String>,
        secondary: Option<String>,
        brightness: Option<u8>,
    ) -> Result<(), String> {
        let prefs = {
            let mut inner = self.inner.lock().unwrap();
            if let Some(m) = mode {
                inner.state.rgb.mode = m;
            }
            if let Some(p) = primary {
                inner.state.rgb.primary = p;
            }
            if let Some(s) = secondary {
                inner.state.rgb.secondary = s;
            }
            if let Some(b) = brightness {
                inner.state.rgb.brightness = b.min(100);
            }
            save_prefs(&inner.prefs_path, &inner.state.rgb);
            inner.state.rgb.clone()
        };

        let dev = open_wooting_hid().ok_or("Wooting 80HE not connected.")?;
        if prefs.mode == "profile" {
            let _ = dev.send_cmd(CMD_RESET_ALL_RGB, 0, 0, 0, 0);
        } else {
            let matrix = build_rgb_matrix(&prefs);
            if !dev.write_rgb_matrix(&matrix) {
                return Err("Failed to send RGB frame to Wooting 80HE.".to_string());
            }
        }
        drop(dev);
        self.push_state();
        Ok(())
    }

    fn paint_key(&self, row: u8, col: u8, color: String) -> Result<(), String> {
        let prefs = {
            let mut inner = self.inner.lock().unwrap();
            if inner.state.rgb.mode == "profile" {
                inner.state.rgb.mode = "custom".to_string();
            }
            inner.state.rgb.painted.retain(|k| !(k.row == row && k.col == col));
            if !color.is_empty() {
                inner.state.rgb.painted.push(PaintedKey { row, col, color });
            }
            save_prefs(&inner.prefs_path, &inner.state.rgb);
            inner.state.rgb.clone()
        };
        let dev = open_wooting_hid().ok_or("Wooting 80HE not connected.")?;
        let matrix = build_rgb_matrix(&prefs);
        if !dev.write_rgb_matrix(&matrix) {
            return Err("Failed to update key LED.".to_string());
        }
        drop(dev);
        self.push_state();
        Ok(())
    }

    fn paint_zone(&self, zone: &str, color: &str) -> Result<(), String> {
        let coords: Vec<(u8, u8)> = match zone {
            "wasd" => vec![(2, 2), (3, 1), (3, 2), (3, 3)],
            "arrows" => vec![(4, 15), (5, 14), (5, 15), (5, 16)],
            "frow" => (0..14).map(|c| (0, c)).collect(),
            "ledbar" => (14..21).map(|c| (0, c)).collect(),
            "nums" => (1..13).map(|c| (1, c)).collect(),
            _ => Vec::new(),
        };
        let prefs = {
            let mut inner = self.inner.lock().unwrap();
            if inner.state.rgb.mode == "profile" {
                inner.state.rgb.mode = "custom".to_string();
            }
            for &(r, c) in &coords {
                inner.state.rgb.painted.retain(|k| !(k.row == r && k.col == c));
                inner.state.rgb.painted.push(PaintedKey {
                    row: r,
                    col: c,
                    color: color.to_string(),
                });
            }
            save_prefs(&inner.prefs_path, &inner.state.rgb);
            inner.state.rgb.clone()
        };
        let dev = open_wooting_hid().ok_or("Wooting 80HE not connected.")?;
        let matrix = build_rgb_matrix(&prefs);
        if !dev.write_rgb_matrix(&matrix) {
            return Err("Failed to update zone LEDs.".to_string());
        }
        drop(dev);
        self.push_state();
        Ok(())
    }

    fn clear_paint(&self) -> Result<(), String> {
        let prefs = {
            let mut inner = self.inner.lock().unwrap();
            inner.state.rgb.painted.clear();
            save_prefs(&inner.prefs_path, &inner.state.rgb);
            inner.state.rgb.clone()
        };
        let dev = open_wooting_hid().ok_or("Wooting 80HE not connected.")?;
        if prefs.mode == "profile" {
            let _ = dev.send_cmd(CMD_RESET_ALL_RGB, 0, 0, 0, 0);
        } else {
            let matrix = build_rgb_matrix(&prefs);
            let _ = dev.write_rgb_matrix(&matrix);
        }
        drop(dev);
        self.push_state();
        Ok(())
    }

    fn push_state(&self) {
        let notify = {
            let mut inner = self.inner.lock().unwrap();
            let json = serde_json::to_string(&inner.state).unwrap_or_else(|_| "{}".to_string());
            if json != inner.last_json {
                inner.last_json = json.clone();
                Some(json)
            } else {
                None
            }
        };
        if let Some(json) = notify {
            let inner = self.inner.lock().unwrap();
            if let Some(ref cb) = inner.on_change {
                cb(json);
            }
        }
    }
}
