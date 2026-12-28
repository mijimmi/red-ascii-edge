#![allow(non_snake_case, non_camel_case_types, clippy::upper_case_acronyms)]

use std::ffi::c_void;

pub type BOOL = i32;
pub type DWORD = u32;
pub type UINT = u32;
pub type LONG = i32;
pub type WPARAM = usize;
pub type LPARAM = isize;
pub type LRESULT = isize;
pub type ATOM = u16;
pub type HANDLE = *mut c_void;
pub type HWND = *mut c_void;
pub type HINSTANCE = *mut c_void;
pub type HMONITOR = *mut c_void;
pub type HRAWINPUT = *mut c_void;
pub type HWINEVENTHOOK = *mut c_void;
pub type HICON = *mut c_void;
pub type HCURSOR = *mut c_void;
pub type HBRUSH = *mut c_void;
pub type HMENU = *mut c_void;

pub const HWND_MESSAGE: HWND = (-3isize) as HWND;
pub const HWND_TOP: HWND = 0 as HWND;

pub const GWL_STYLE: i32 = -16;
pub const GWL_EXSTYLE: i32 = -20;
pub const GW_OWNER: UINT = 4;

pub const WS_CAPTION: isize = 0x00C0_0000;
pub const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
pub const WS_EX_APPWINDOW: isize = 0x0004_0000;
pub const WS_EX_NOACTIVATE: isize = 0x0800_0000;

pub const MONITOR_DEFAULTTONULL: DWORD = 0;
pub const MONITOR_DEFAULTTONEAREST: DWORD = 2;

pub const WM_DESTROY: UINT = 0x0002;
pub const WM_CLOSE: UINT = 0x0010;
pub const WM_ENDSESSION: UINT = 0x0016;
pub const WM_SETCURSOR: UINT = 0x0020;
pub const WM_INPUT: UINT = 0x00FF;
pub const WM_TIMER: UINT = 0x0113;
pub const WM_MOUSEMOVE: UINT = 0x0200;
pub const HTCLIENT: u16 = 1;

pub const RIDEV_INPUTSINK: DWORD = 0x0000_0100;
pub const RID_HEADER: UINT = 0x1000_0005;
pub const RIDI_DEVICENAME: UINT = 0x2000_0007;

pub const INPUT_MOUSE: DWORD = 0;
pub const INPUT_KEYBOARD: DWORD = 1;
pub const MOUSEEVENTF_MOVE: DWORD = 0x0001;
pub const KEYEVENTF_EXTENDEDKEY: DWORD = 0x0001;
pub const KEYEVENTF_KEYUP: DWORD = 0x0002;

pub const VK_TAB: i32 = 0x09;
pub const VK_MENU: i32 = 0x12;
pub const VK_LWIN: i32 = 0x5B;
pub const VK_RWIN: i32 = 0x5C;

pub const EVENT_SYSTEM_FOREGROUND: DWORD = 0x0003;
pub const EVENT_OBJECT_SHOW: DWORD = 0x8002;
pub const EVENT_OBJECT_LOCATIONCHANGE: DWORD = 0x800B;
pub const OBJID_WINDOW: LONG = 0;
pub const OBJID_CURSOR: LONG = -9;
pub const WINEVENT_OUTOFCONTEXT: DWORD = 0x0000;

pub const HIGH_PRIORITY_CLASS: DWORD = 0x0000_0080;
pub const PROCESS_QUERY_LIMITED_INFORMATION: DWORD = 0x1000;
pub const DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2: isize = -4;

pub const ASFW_ANY: DWORD = u32::MAX;
pub const SMTO_ABORTIFHUNG: UINT = 0x0002;
pub const SWP_NOSIZE: UINT = 0x0001;
pub const SWP_NOMOVE: UINT = 0x0002;
pub const SWP_NOACTIVATE: UINT = 0x0010;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct POINT {
    pub x: LONG,
    pub y: LONG,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct GUITHREADINFO {
    pub cbSize: DWORD,
    pub flags: DWORD,
    pub hwndActive: HWND,
    pub hwndFocus: HWND,
    pub hwndCapture: HWND,
    pub hwndMenuOwner: HWND,
    pub hwndMoveSize: HWND,
    pub hwndCaret: HWND,
    pub rcCaret: RECT,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct CURSORINFO {
    pub cbSize: DWORD,
    pub flags: DWORD,
    pub hCursor: HCURSOR,
    pub ptScreenPos: POINT,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct RECT {
    pub left: LONG,
    pub top: LONG,
    pub right: LONG,
    pub bottom: LONG,
}

#[repr(C)]
pub struct MONITORINFO {
    pub cbSize: DWORD,
    pub rcMonitor: RECT,
    pub rcWork: RECT,
    pub dwFlags: DWORD,
}

impl Default for MONITORINFO {
    fn default() -> Self {
        Self {
            cbSize: std::mem::size_of::<Self>() as DWORD,
            rcMonitor: RECT::default(),
            rcWork: RECT::default(),
            dwFlags: 0,
        }
    }
}

#[repr(C)]
pub struct POINTER_DEVICE_INFO {
    pub displayOrientation: DWORD,
    pub device: HANDLE,
    pub pointerDeviceType: i32,
    pub monitor: HMONITOR,
    pub startingCursorId: u32,
    pub maxActiveContacts: u16,
    pub productString: [u16; 520],
}

impl Default for POINTER_DEVICE_INFO {
    fn default() -> Self {
        Self {
            displayOrientation: 0,
            device: std::ptr::null_mut(),
            pointerDeviceType: 0,
            monitor: std::ptr::null_mut(),
            startingCursorId: 0,
            maxActiveContacts: 0,
            productString: [0; 520],
        }
    }
}

#[repr(C)]
pub struct RAWINPUTDEVICE {
    pub usUsagePage: u16,
    pub usUsage: u16,
    pub dwFlags: DWORD,
    pub hwndTarget: HWND,
}

#[repr(C)]
#[derive(Default)]
pub struct RAWINPUTHEADER {
    pub dwType: DWORD,
    pub dwSize: DWORD,
    pub hDevice: HANDLE,
    pub wParam: WPARAM,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MOUSEINPUT {
    pub dx: LONG,
    pub dy: LONG,
    pub mouseData: DWORD,
    pub dwFlags: DWORD,
    pub time: DWORD,
    pub dwExtraInfo: usize,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct KEYBDINPUT {
    pub wVk: u16,
    pub wScan: u16,
    pub dwFlags: DWORD,
    pub time: DWORD,
    pub dwExtraInfo: usize,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub union INPUT_UNION {
    pub mi: MOUSEINPUT,
    pub ki: KEYBDINPUT,
    pub _pad: [u64; 4],
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct INPUT {
    pub r#type: DWORD,
    pub u: INPUT_UNION,
}

impl INPUT {
    pub fn mouse_move(dx: LONG, dy: LONG) -> Self {
        Self {
            r#type: INPUT_MOUSE,
            u: INPUT_UNION {
                mi: MOUSEINPUT {
                    dx,
                    dy,
                    mouseData: 0,
                    dwFlags: MOUSEEVENTF_MOVE,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }

    pub fn key(vk: u16, flags: DWORD) -> Self {
        Self {
            r#type: INPUT_KEYBOARD,
            u: INPUT_UNION {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        }
    }
}

#[repr(C)]
pub struct MSG {
    pub hwnd: HWND,
    pub message: UINT,
    pub wParam: WPARAM,
    pub lParam: LPARAM,
    pub time: DWORD,
    pub pt: POINT,
    pub lPrivate: DWORD,
}

pub type WNDPROC = Option<unsafe extern "system" fn(HWND, UINT, WPARAM, LPARAM) -> LRESULT>;
pub type WNDENUMPROC = Option<unsafe extern "system" fn(HWND, LPARAM) -> BOOL>;
pub type WINEVENTPROC =
    Option<unsafe extern "system" fn(HWINEVENTHOOK, DWORD, HWND, LONG, LONG, DWORD, DWORD)>;

#[repr(C)]
pub struct WNDCLASSW {
    pub style: UINT,
    pub lpfnWndProc: WNDPROC,
    pub cbClsExtra: i32,
    pub cbWndExtra: i32,
    pub hInstance: HINSTANCE,
    pub hIcon: HICON,
    pub hCursor: HCURSOR,
    pub hbrBackground: HBRUSH,
    pub lpszMenuName: *const u16,
    pub lpszClassName: *const u16,
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

pub fn makelparam(lo: u16, hi: u16) -> LPARAM {
    ((lo as usize) | ((hi as usize) << 16)) as LPARAM
}

#[link(name = "user32")]
extern "system" {
    pub fn RegisterClassW(wc: *const WNDCLASSW) -> ATOM;
    pub fn CreateWindowExW(
        ex_style: DWORD,
        class_name: *const u16,
        window_name: *const u16,
        style: DWORD,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: HMENU,
        instance: HINSTANCE,
        param: *mut c_void,
    ) -> HWND;
    pub fn FindWindowExW(
        parent: HWND,
        child_after: HWND,
        class_name: *const u16,
        window_name: *const u16,
    ) -> HWND;
    pub fn DefWindowProcW(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> LRESULT;
    pub fn PostMessageW(hwnd: HWND, msg: UINT, wp: WPARAM, lp: LPARAM) -> BOOL;
    pub fn PostQuitMessage(exit_code: i32);
    pub fn GetMessageW(msg: *mut MSG, hwnd: HWND, min: UINT, max: UINT) -> BOOL;
    pub fn DispatchMessageW(msg: *const MSG) -> LRESULT;
    pub fn SendMessageTimeoutW(
        hwnd: HWND,
        msg: UINT,
        wp: WPARAM,
        lp: LPARAM,
        flags: UINT,
        timeout: UINT,
        result: *mut usize,
    ) -> LRESULT;

    pub fn SetTimer(hwnd: HWND, id: usize, elapse: UINT, func: *const c_void) -> usize;
    pub fn KillTimer(hwnd: HWND, id: usize) -> BOOL;

    pub fn RegisterRawInputDevices(devices: *const RAWINPUTDEVICE, num: UINT, size: UINT) -> BOOL;
    pub fn GetRawInputData(
        raw: HRAWINPUT,
        cmd: UINT,
        data: *mut c_void,
        size: *mut UINT,
        header_size: UINT,
    ) -> UINT;
    pub fn GetRawInputDeviceInfoW(
        dev: HANDLE,
        cmd: UINT,
        data: *mut c_void,
        size: *mut UINT,
    ) -> UINT;
    pub fn GetPointerDevices(count: *mut u32, devices: *mut POINTER_DEVICE_INFO) -> BOOL;

    pub fn SetProcessDpiAwarenessContext(value: isize) -> BOOL;
    pub fn SetWinEventHook(
        event_min: DWORD,
        event_max: DWORD,
        mod_dll: HINSTANCE,
        proc: WINEVENTPROC,
        pid: DWORD,
        tid: DWORD,
        flags: DWORD,
    ) -> HWINEVENTHOOK;
    pub fn UnhookWinEvent(hook: HWINEVENTHOOK) -> BOOL;

    pub fn EnumWindows(cb: WNDENUMPROC, lp: LPARAM) -> BOOL;
    pub fn IsWindow(hwnd: HWND) -> BOOL;
    pub fn IsWindowVisible(hwnd: HWND) -> BOOL;
    pub fn IsIconic(hwnd: HWND) -> BOOL;
    pub fn IsHungAppWindow(hwnd: HWND) -> BOOL;
    pub fn GetWindowRect(hwnd: HWND, rect: *mut RECT) -> BOOL;
    pub fn GetClassNameW(hwnd: HWND, buf: *mut u16, max: i32) -> i32;
    pub fn GetWindow(hwnd: HWND, cmd: UINT) -> HWND;
    pub fn GetWindowLongPtrW(hwnd: HWND, idx: i32) -> isize;
    pub fn SetWindowLongPtrW(hwnd: HWND, idx: i32, new_val: isize) -> isize;
    pub fn GetWindowThreadProcessId(hwnd: HWND, pid: *mut DWORD) -> DWORD;

    pub fn MonitorFromWindow(hwnd: HWND, flags: DWORD) -> HMONITOR;
    pub fn MonitorFromPoint(pt: POINT, flags: DWORD) -> HMONITOR;
    pub fn GetMonitorInfoW(mon: HMONITOR, info: *mut MONITORINFO) -> BOOL;

    pub fn GetCursorPos(pt: *mut POINT) -> BOOL;
    pub fn GetCursorInfo(pci: *mut CURSORINFO) -> BOOL;
    pub fn SetCursor(hcursor: HCURSOR) -> HCURSOR;
    pub fn GetClipCursor(rect: *mut RECT) -> BOOL;
    pub fn GetGUIThreadInfo(id_thread: DWORD, pgui: *mut GUITHREADINFO) -> BOOL;
    pub fn SetCursorPos(x: i32, y: i32) -> BOOL;
    pub fn SendInput(count: UINT, inputs: *const INPUT, size: i32) -> UINT;
    pub fn GetAsyncKeyState(vkey: i32) -> i16;

    pub fn GetForegroundWindow() -> HWND;
    pub fn SetForegroundWindow(hwnd: HWND) -> BOOL;
    pub fn AllowSetForegroundWindow(pid: DWORD) -> BOOL;
    pub fn BringWindowToTop(hwnd: HWND) -> BOOL;
    pub fn SetActiveWindow(hwnd: HWND) -> HWND;
    pub fn SetFocus(hwnd: HWND) -> HWND;
    pub fn AttachThreadInput(attach: DWORD, attach_to: DWORD, f_attach: BOOL) -> BOOL;
    pub fn SetWindowPos(
        hwnd: HWND,
        insert_after: HWND,
        x: i32,
        y: i32,
        cx: i32,
        cy: i32,
        flags: UINT,
    ) -> BOOL;
    pub fn SwitchToThisWindow(hwnd: HWND, alt_tab: BOOL);
}

#[link(name = "kernel32")]
extern "system" {
    pub fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
    pub fn GetCurrentProcess() -> HANDLE;
    pub fn GetCurrentThreadId() -> DWORD;
    pub fn SetPriorityClass(process: HANDLE, class: DWORD) -> BOOL;
    pub fn GetTickCount64() -> u64;
    pub fn SetLastError(err: DWORD);
    pub fn GetLastError() -> DWORD;
    pub fn OpenProcess(access: DWORD, inherit: BOOL, pid: DWORD) -> HANDLE;
    pub fn CloseHandle(h: HANDLE) -> BOOL;
    pub fn QueryFullProcessImageNameW(
        process: HANDLE,
        flags: DWORD,
        exe_name: *mut u16,
        size: *mut DWORD,
    ) -> BOOL;
}
