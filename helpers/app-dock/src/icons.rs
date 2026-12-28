use std::collections::HashMap;
use std::ffi::c_void;
use std::fs;
use std::mem::size_of;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use windows::core::PCWSTR;
use windows::Win32::Foundation::{HWND, LPARAM, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CreateCompatibleDC, DeleteDC, DeleteObject, GetDIBits, GetObjectW, BITMAP, BITMAPINFO,
    BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS, HBITMAP, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    ExtractIconExW, IShellItemImageFactory, SHCreateItemFromParsingName, SHDefExtractIconW,
    SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
};
use windows::Win32::UI::WindowsAndMessaging::{
    DestroyIcon, GetClassLongPtrW, GetIconInfo, SendMessageTimeoutW, GCLP_HICON, GCLP_HICONSM,
    HICON, ICONINFO, ICON_BIG, ICON_SMALL2, SMTO_ABORTIFHUNG, WM_GETICON,
};

pub struct IconCache {
    dir: PathBuf,
    mem: Mutex<HashMap<String, Option<Vec<u8>>>>,
}

impl IconCache {
    pub fn new(dir: PathBuf) -> Self {
        let _ = fs::create_dir_all(&dir);
        Self {
            dir,
            mem: Mutex::new(HashMap::new()),
        }
    }

    pub fn key_for_path(exe_path: &str) -> String {
        let lower = exe_path.to_lowercase();
        let mut h: u64 = 0xcbf29ce484222325;
        for b in lower.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        format!("{h:016x}")
    }

    pub fn get_by_key(&self, key: &str) -> Option<Vec<u8>> {
        if key.is_empty() || key.len() > 32 || !key.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        if let Some(entry) = self.mem.lock().unwrap().get(key) {
            return entry.clone();
        }
        let path = self.dir.join(format!("{key}.png"));
        if let Ok(bytes) = fs::read(&path) {
            self.mem.lock().unwrap().insert(key.to_string(), Some(bytes.clone()));
            return Some(bytes);
        }
        None
    }

    pub fn ensure_icon(&self, exe_path: &str, hwnd: HWND) -> Option<String> {
        if exe_path.is_empty() {
            return None;
        }
        let key = Self::key_for_path(exe_path);
        {
            let guard = self.mem.lock().unwrap();
            if let Some(entry) = guard.get(&key) {
                return entry.as_ref().map(|_| key);
            }
        }

        let file = self.dir.join(format!("{key}.png"));
        if let Ok(bytes) = fs::read(&file) {
            if !bytes.is_empty() {
                self.mem.lock().unwrap().insert(key.clone(), Some(bytes));
                return Some(key);
            }
        }

        let png = extract_via_shell(exe_path)
            .or_else(|| if !hwnd.0.is_null() { extract_from_window(hwnd) } else { None })
            .or_else(|| extract_via_shdef(exe_path))
            .or_else(|| extract_via_extract_icon(exe_path));

        if let Some(bytes) = png {
            let _ = fs::write(&file, &bytes);
            self.mem.lock().unwrap().insert(key.clone(), Some(bytes));
            Some(key)
        } else {
            self.mem.lock().unwrap().insert(key, None);
            None
        }
    }
}

fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn extract_via_shell(exe_path: &str) -> Option<Vec<u8>> {
    if !Path::new(exe_path).exists() {
        return None;
    }
    let wide = to_wide(exe_path);
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(PCWSTR(wide.as_ptr()), None).ok()?;
        let hbm = factory
            .GetImage(SIZE { cx: 128, cy: 128 }, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
            .ok()?;
        let out = hbitmap_to_png(hbm);
        let _ = DeleteObject(HGDIOBJ(hbm.0));
        out
    }
}

fn extract_from_window(hwnd: HWND) -> Option<Vec<u8>> {
    unsafe {
        let mut res: usize = 0;
        let mut hicon = HICON::default();
        if SendMessageTimeoutW(
            hwnd,
            WM_GETICON,
            WPARAM(ICON_BIG as usize),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            120,
            Some(&mut res),
        )
        .0 != 0
            && res != 0
        {
            hicon = HICON(res as *mut c_void);
        }
        if hicon.0.is_null()
            && SendMessageTimeoutW(
                hwnd,
                WM_GETICON,
                WPARAM(ICON_SMALL2 as usize),
                LPARAM(0),
                SMTO_ABORTIFHUNG,
                120,
                Some(&mut res),
            )
            .0 != 0
            && res != 0
        {
            hicon = HICON(res as *mut c_void);
        }
        if hicon.0.is_null() {
            let ptr = GetClassLongPtrW(hwnd, GCLP_HICON);
            if ptr != 0 {
                hicon = HICON(ptr as *mut c_void);
            }
        }
        if hicon.0.is_null() {
            let ptr = GetClassLongPtrW(hwnd, GCLP_HICONSM);
            if ptr != 0 {
                hicon = HICON(ptr as *mut c_void);
            }
        }
        if hicon.0.is_null() {
            return None;
        }
        hicon_to_png(hicon)
    }
}

fn extract_via_shdef(exe_path: &str) -> Option<Vec<u8>> {
    if !Path::new(exe_path).exists() {
        return None;
    }
    let wide = to_wide(exe_path);
    unsafe {
        let mut large = HICON::default();
        let mut small = HICON::default();
        let hr = SHDefExtractIconW(
            PCWSTR(wide.as_ptr()),
            0,
            0,
            Some(&mut large),
            Some(&mut small),
            64,
        );
        let chosen = if !large.0.is_null() { large } else { small };
        let out = if hr.is_ok() && !chosen.0.is_null() {
            hicon_to_png(chosen)
        } else {
            None
        };
        if !large.0.is_null() {
            let _ = DestroyIcon(large);
        }
        if !small.0.is_null() {
            let _ = DestroyIcon(small);
        }
        out
    }
}

fn extract_via_extract_icon(exe_path: &str) -> Option<Vec<u8>> {
    if !Path::new(exe_path).exists() {
        return None;
    }
    let wide = to_wide(exe_path);
    unsafe {
        let mut icon = HICON::default();
        if ExtractIconExW(PCWSTR(wide.as_ptr()), 0, Some(&mut icon), None, 1) == 0
            || icon.0.is_null()
        {
            return None;
        }
        let out = hicon_to_png(icon);
        let _ = DestroyIcon(icon);
        out
    }
}

unsafe fn hbitmap_to_png(hbm: HBITMAP) -> Option<Vec<u8>> {
    let mut bm = BITMAP::default();
    if GetObjectW(
        HGDIOBJ(hbm.0),
        size_of::<BITMAP>() as i32,
        Some(&mut bm as *mut _ as *mut c_void),
    ) == 0
    {
        return None;
    }
    let (w, h) = (bm.bmWidth, bm.bmHeight);
    if !(1..=512).contains(&w) || !(1..=512).contains(&h) {
        return None;
    }

    let dc = CreateCompatibleDC(None);
    if dc.0.is_null() {
        return None;
    }
    // Negative biHeight guarantees a top-down DIB regardless of whether hbm is bottom-up or top-down!
    let mut bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let mut px = vec![0u8; (w as usize) * (h as usize) * 4];
    let lines = GetDIBits(
        dc,
        hbm,
        0,
        h as u32,
        Some(px.as_mut_ptr() as *mut c_void),
        &mut bi,
        DIB_RGB_COLORS,
    );
    let _ = DeleteDC(dc);
    if lines == 0 {
        return None;
    }

    let has_alpha = px.chunks_exact(4).any(|p| p[3] != 0);
    for p in px.chunks_exact_mut(4) {
        p.swap(0, 2); // BGRA -> RGBA
        if !has_alpha {
            p[3] = 255;
        }
    }

    // Downscale cleanly to 96x96 if larger so icon payload stays small and sharp
    if w > 96 || h > 96 {
        let (dw, dh, scaled) = downscale_rgba(w as u32, h as u32, &px, 96);
        Some(encode_png(dw, dh, &scaled))
    } else {
        Some(encode_png(w as u32, h as u32, &px))
    }
}

unsafe fn hicon_to_png(icon: HICON) -> Option<Vec<u8>> {
    let mut info = ICONINFO::default();
    if GetIconInfo(icon, &mut info).is_err() {
        return None;
    }
    let result = (|| {
        if info.hbmColor.0.is_null() {
            return None;
        }
        let mut bm = BITMAP::default();
        if GetObjectW(
            HGDIOBJ(info.hbmColor.0),
            size_of::<BITMAP>() as i32,
            Some(&mut bm as *mut _ as *mut c_void),
        ) == 0
        {
            return None;
        }
        let (w, h) = (bm.bmWidth, bm.bmHeight);
        if !(1..=512).contains(&w) || !(1..=512).contains(&h) {
            return None;
        }
        let dc = CreateCompatibleDC(None);
        if dc.0.is_null() {
            return None;
        }
        let read = |hbm: HBITMAP| -> Option<Vec<u8>> {
            let mut bi = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: w,
                    biHeight: -h, // top-down
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut buf = vec![0u8; (w as usize) * (h as usize) * 4];
            let lines = GetDIBits(
                dc,
                hbm,
                0,
                h as u32,
                Some(buf.as_mut_ptr() as *mut c_void),
                &mut bi,
                DIB_RGB_COLORS,
            );
            (lines != 0).then_some(buf)
        };
        let color = read(info.hbmColor);
        let need_mask = color
            .as_ref()
            .is_some_and(|c| c.chunks_exact(4).all(|p| p[3] == 0));
        let mask = if need_mask && !info.hbmMask.0.is_null() {
            read(info.hbmMask)
        } else {
            None
        };
        let _ = DeleteDC(dc);

        let mut px = color?;
        for (i, p) in px.chunks_exact_mut(4).enumerate() {
            p.swap(0, 2); // BGRA -> RGBA
            if let Some(m) = &mask {
                p[3] = if m[i * 4] == 0 { 255 } else { 0 };
            }
        }
        if w > 96 || h > 96 {
            let (dw, dh, scaled) = downscale_rgba(w as u32, h as u32, &px, 96);
            Some(encode_png(dw, dh, &scaled))
        } else {
            Some(encode_png(w as u32, h as u32, &px))
        }
    })();

    if !info.hbmColor.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(info.hbmColor.0));
    }
    if !info.hbmMask.0.is_null() {
        let _ = DeleteObject(HGDIOBJ(info.hbmMask.0));
    }
    result
}

fn downscale_rgba(sw: u32, sh: u32, src: &[u8], target: u32) -> (u32, u32, Vec<u8>) {
    let mut dst = vec![0u8; (target * target * 4) as usize];
    let sx_scale = sw as f32 / target as f32;
    let sy_scale = sh as f32 / target as f32;
    for y in 0..target {
        let y0 = (y as f32 * sy_scale).floor() as u32;
        let y1 = (((y + 1) as f32 * sy_scale).ceil() as u32).min(sh).max(y0 + 1);
        for x in 0..target {
            let x0 = (x as f32 * sx_scale).floor() as u32;
            let x1 = (((x + 1) as f32 * sx_scale).ceil() as u32).min(sw).max(x0 + 1);
            let (mut r, mut g, mut b, mut a, mut n) = (0f32, 0f32, 0f32, 0f32, 0f32);
            for py in y0..y1 {
                for px in x0..x1 {
                    let idx = ((py * sw + px) * 4) as usize;
                    let alpha = src[idx + 3] as f32 / 255.0;
                    r += src[idx] as f32 * alpha;
                    g += src[idx + 1] as f32 * alpha;
                    b += src[idx + 2] as f32 * alpha;
                    a += alpha;
                    n += 1.0;
                }
            }
            let out_idx = ((y * target + x) * 4) as usize;
            if a > 0.001 {
                dst[out_idx] = (r / a).clamp(0.0, 255.0) as u8;
                dst[out_idx + 1] = (g / a).clamp(0.0, 255.0) as u8;
                dst[out_idx + 2] = (b / a).clamp(0.0, 255.0) as u8;
                dst[out_idx + 3] = ((a / n) * 255.0).clamp(0.0, 255.0) as u8;
            }
        }
    }
    (target, target, dst)
}

/// Zero-dependency RGBA PNG encoder (stored deflate blocks; fast and tiny for 96x96 icons).
pub fn encode_png(w: u32, h: u32, rgba: &[u8]) -> Vec<u8> {
    let mut raw = Vec::with_capacity((w as usize * 4 + 1) * h as usize);
    for row in rgba.chunks(w as usize * 4).take(h as usize) {
        raw.push(0); // filter: none
        raw.extend_from_slice(row);
    }
    let mut z = vec![0x78, 0x01];
    let mut blocks = raw.chunks(65_535).peekable();
    while let Some(b) = blocks.next() {
        z.push(u8::from(blocks.peek().is_none()));
        let len = b.len() as u16;
        z.extend_from_slice(&len.to_le_bytes());
        z.extend_from_slice(&(!len).to_le_bytes());
        z.extend_from_slice(b);
    }
    z.extend_from_slice(&adler32(&raw).to_be_bytes());

    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&w.to_be_bytes());
    ihdr.extend_from_slice(&h.to_be_bytes());
    ihdr.extend_from_slice(&[8, 6, 0, 0, 0]); // 8-bit RGBA

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    for (kind, data) in [(&b"IHDR"[..], &ihdr[..]), (b"IDAT", &z), (b"IEND", &[])] {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        out.extend_from_slice(&crc32(&out[start..]).to_be_bytes());
    }
    out
}

fn adler32(data: &[u8]) -> u32 {
    let (mut a, mut b) = (1u32, 0u32);
    for &x in data {
        a = (a + x as u32) % 65_521;
        b = (b + a) % 65_521;
    }
    (b << 16) | a
}

fn crc32(data: &[u8]) -> u32 {
    let mut c = 0xFFFF_FFFFu32;
    for &x in data {
        c ^= x as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB8_8320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
    }
    !c
}
