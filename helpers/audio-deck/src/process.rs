//! Names of running programs.
use common::wide;
use std::ptr::{null, null_mut};
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::{Diagnostics::ToolHelp::*, Threading::*};

/// The first running process that `want` accepts, as (id, name without .exe).
fn find(want: impl Fn(u32, &str) -> bool) -> Option<(u32, String)> {
    unsafe {
        let all = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if all == INVALID_HANDLE_VALUE { return None; }
        let mut e: PROCESSENTRY32W = std::mem::zeroed();
        e.dwSize = std::mem::size_of_val(&e) as u32;
        let (mut more, mut hit) = (Process32FirstW(all, &mut e), None);
        while more != 0 && hit.is_none() {
            let len = e.szExeFile.iter().position(|c| *c == 0).unwrap_or(0);
            let name = String::from_utf16_lossy(&e.szExeFile[..len]);
            let name = if name.to_ascii_lowercase().ends_with(".exe") { &name[..name.len() - 4] } else { &name };
            if want(e.th32ProcessID, name) { hit = Some((e.th32ProcessID, name.to_string())); }
            more = Process32NextW(all, &mut e);
        }
        CloseHandle(all);
        hit
    }
}
pub fn path(pid: u32) -> Option<String> {
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() { return None; }
        let (mut buf, mut n) = ([0u16; 1024], 1024);
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) != 0;
        CloseHandle(h);
        ok.then(|| String::from_utf16_lossy(&buf[..n as usize]))
    }
}
pub fn name(pid: u32) -> Option<String> {
    if let Some(p) = path(pid) { return std::path::Path::new(&p).file_stem().map(|s| s.to_string_lossy().into_owned()); }
    find(|id, _| id == pid).map(|p| p.1) // protected programs do not tell their path
}
pub fn running(name: &str) -> Option<String> { find(|_, n| n.eq_ignore_ascii_case(name)).and_then(|p| path(p.0)) }

/// What a program calls itself, for example "Google Chrome".
pub fn description(path: &str) -> Option<String> {
    unsafe {
        let p = wide(path);
        let size = GetFileVersionInfoSizeW(p.as_ptr(), null_mut());
        if size == 0 { return None; }
        let mut data = vec![0u8; size as usize];
        if GetFileVersionInfoW(p.as_ptr(), 0, size, data.as_mut_ptr() as *mut _) == 0 { return None; }
        let ask = |what: &str| { let (mut at, mut n) = (null_mut(), 0); (VerQueryValueW(data.as_ptr() as *const _, wide(what).as_ptr(), &mut at, &mut n) != 0 && n > 0 && at != null::<u8>() as *mut _).then_some((at, n)) };
        let own = ask("\\VarFileInfo\\Translation").filter(|(_, n)| *n >= 4).map(|(at, _)| { let l = at as *const u16; format!("{:04x}{:04x}", l.read_unaligned(), l.add(1).read_unaligned()) });
        own.into_iter().chain(["040904b0", "040904e4", "04090000"].map(String::from)).find_map(|lang| {
            let (at, n) = ask(&format!("\\StringFileInfo\\{lang}\\FileDescription"))?;
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(at as *const u16, n as usize));
            Some(s.trim_end_matches('\0').to_string()).filter(|s| !s.is_empty())
        })
    }
}
