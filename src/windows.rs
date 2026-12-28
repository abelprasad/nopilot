//! Windows shell: raw Win32 FFI, zero dependencies.
//! Event-driven only. Idle = one message loop, two low-level hooks,
//! no timers, no polling, no overlay window until armed.

#![allow(
    non_snake_case,
    dead_code,
    clippy::upper_case_acronyms,
    clippy::too_many_arguments,
    clippy::missing_safety_doc
)]

use nopilot::now_playing::PlaybackStatus;
use nopilot::{normalize, Config, Contact, Edge, Effect, Machine};
use std::ffi::c_void;
use std::ptr::{addr_of_mut, null, null_mut};

type HWND = *mut c_void;
type HHOOK = *mut c_void;
type HANDLE = *mut c_void;
type HINSTANCE = *mut c_void;
type WPARAM = usize;
type LPARAM = isize;
type LRESULT = isize;
type BOOL = i32;

const WM_DESTROY: u32 = 0x0002;
const WM_PAINT: u32 = 0x000F;
const WM_INPUT: u32 = 0x00FF;
const WM_COMMAND: u32 = 0x0111;
const WM_APP: u32 = 0x8000;
const WM_TRAY: u32 = WM_APP + 1;
pub const WM_RESTART_QUIT: u32 = WM_APP + 2;
const WM_ARM: u32 = WM_APP + 3;
const WM_DISARM: u32 = WM_APP + 4;
const WM_MEDIA_SNAPSHOT: u32 = crate::media::WM_MEDIA_SNAPSHOT;
const WM_MOUSEWHEEL: u32 = 0x020A;
const WM_MOUSEHWHEEL: u32 = 0x020E;

// Hook-thread shared state. The low-level hooks run on their own
// thread with their own message loop: Windows silently removes
// WH_*_LL hooks whose thread stalls (LowLevelHooksTimeout), and
// the UI thread stalls on COM/WMI/WLAN during a slide. That is
// how the cursor kept moving and the page kept scrolling while
// armed even though the hook code swallowed everything. Hooks
// now touch only these atomics and post to the main window.
static ARMED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ARM_SUPPRESSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static PAUSED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static ARM_COPILOT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(true);
static PROBE_MODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
static MAIN_HWND: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
static WHEEL_SWALLOWED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static MOVE_SWALLOWED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
use std::sync::atomic::Ordering::SeqCst;
const WM_RBUTTONUP: u32 = 0x0205;
const WM_LBUTTONUP: u32 = 0x0202;

const WH_KEYBOARD_LL: i32 = 13;
const WH_MOUSE_LL: i32 = 14;
const WM_KEYDOWN: u32 = 0x0100;
const WM_KEYUP: u32 = 0x0101;
const WM_SYSKEYDOWN: u32 = 0x0104;
const WM_SYSKEYUP: u32 = 0x0105;
const WM_MOUSEMOVE: u32 = 0x0200;

const VK_CAPITAL: u32 = 0x14;
const VK_ESCAPE: u32 = 0x1B;
const VK_F23: u32 = 0x86; // Copilot key sends Win+Shift+F23
const VK_SNAPSHOT: u32 = 0x2C; // PrintScreen
const VK_S: u32 = 0x53;
const VK_SHIFT: i32 = 0x10;
const VK_LWIN: i32 = 0x5B;
const VK_RWIN: i32 = 0x5C;

const RIDEV_INPUTSINK: u32 = 0x0000_0100;
const RID_INPUT: u32 = 0x1000_0003;
const RIDI_PREPARSEDDATA: u32 = 0x2000_0005;
const RIM_TYPEHID: u32 = 2;

const WS_POPUP: u32 = 0x8000_0000;
const WS_EX_TOPMOST: u32 = 0x0000_0008;
const WS_EX_TOOLWINDOW: u32 = 0x0000_0080;
const WS_EX_LAYERED: u32 = 0x0008_0000;
const WS_EX_TRANSPARENT: u32 = 0x0000_0020;
const WS_EX_NOACTIVATE: u32 = 0x0800_0000;
const SW_HIDE: i32 = 0;
const SW_SHOWNOACTIVATE: i32 = 4;
const LWA_ALPHA: u32 = 0x2;
const CW_USEDEFAULT: i32 = -2147483648i32;
const HWND_MESSAGE: isize = -3;
const IDI_APPLICATION: usize = 32512;
const IDC_ARROW: usize = 32512;
const ERROR_ALREADY_EXISTS: u32 = 183;

const NIM_ADD: u32 = 0;
const NIM_DELETE: u32 = 2;
const NIF_MESSAGE: u32 = 0x1;
const NIF_ICON: u32 = 0x2;
const NIF_TIP: u32 = 0x4;
const MF_STRING: u32 = 0x0;
const MF_SEPARATOR: u32 = 0x800;
const TPM_RETURNCMD: u32 = 0x100;
const TPM_RIGHTBUTTON: u32 = 0x2;

#[repr(C)]
struct WNDCLASSW {
    style: u32,
    lpfnWndProc: Option<unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT>,
    cbClsExtra: i32,
    cbWndExtra: i32,
    hInstance: HINSTANCE,
    hIcon: *mut c_void,
    hCursor: *mut c_void,
    hbrBackground: *mut c_void,
    lpszMenuName: *const u16,
    lpszClassName: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct POINT {
    x: i32,
    y: i32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct RECT {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

#[repr(C)]
struct MSG {
    hwnd: HWND,
    message: u32,
    wParam: WPARAM,
    lParam: LPARAM,
    time: u32,
    pt: POINT,
    lPrivate: u32,
}

#[repr(C)]
struct PAINTSTRUCT {
    hdc: *mut c_void,
    fErase: BOOL,
    rcPaint: RECT,
    fRestore: BOOL,
    fIncUpdate: BOOL,
    rgbReserved: [u8; 32],
}

#[repr(C)]
struct KBDLLHOOKSTRUCT {
    vkCode: u32,
    scanCode: u32,
    flags: u32,
    time: u32,
    dwExtraInfo: usize,
}

#[repr(C)]
struct RAWINPUTDEVICE {
    usUsagePage: u16,
    usUsage: u16,
    dwFlags: u32,
    hwndTarget: HWND,
}

#[repr(C)]
struct NOTIFYICONDATAW {
    cbSize: u32,
    hWnd: HWND,
    uID: u32,
    uFlags: u32,
    uCallbackMessage: u32,
    hIcon: *mut c_void,
    szTip: [u16; 128],
    dwState: u32,
    dwStateMask: u32,
    szInfo: [u16; 256],
    uVersion: u32,
    szInfoTitle: [u16; 64],
    dwInfoFlags: u32,
    guidItem: [u8; 16],
    hBalloonIcon: *mut c_void,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct HIDP_CAPS {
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

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct HIDP_VALUE_CAPS {
    usage_page: u16,
    report_id: u8,
    is_alias: u8,
    bit_field: u16,
    link_collection: u16,
    link_usage: u16,
    link_usage_page: u16,
    is_range: u8,
    is_string_range: u8,
    is_designator_range: u8,
    is_absolute: u8,
    has_null: u8,
    reserved: u8,
    bit_size: u16,
    report_count: u16,
    reserved2: [u16; 5],
    units_exp: u32,
    units: u32,
    logical_min: i32,
    logical_max: i32,
    physical_min: i32,
    physical_max: i32,
    // range / not-range union, 8 u16s; first two are usage min/max or usage
    union: [u16; 8],
}

#[link(name = "user32")]
extern "system" {
    fn RegisterClassW(c: *const WNDCLASSW) -> u16;
    fn CreateWindowExW(
        ex: u32,
        class: *const u16,
        name: *const u16,
        style: u32,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        parent: HWND,
        menu: *mut c_void,
        inst: HINSTANCE,
        param: *mut c_void,
    ) -> HWND;
    fn DefWindowProcW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT;
    fn DestroyWindow(h: HWND) -> BOOL;
    fn ShowWindow(h: HWND, cmd: i32) -> BOOL;
    fn GetMessageW(m: *mut MSG, h: HWND, min: u32, max: u32) -> BOOL;
    fn TranslateMessage(m: *const MSG) -> BOOL;
    fn DispatchMessageW(m: *const MSG) -> LRESULT;
    fn PostQuitMessage(code: i32);
    fn SetWindowsHookExW(
        id: i32,
        proc: unsafe extern "system" fn(i32, WPARAM, LPARAM) -> LRESULT,
        inst: HINSTANCE,
        thread: u32,
    ) -> HHOOK;
    fn CallNextHookEx(h: HHOOK, code: i32, w: WPARAM, l: LPARAM) -> LRESULT;
    fn UnhookWindowsHookEx(h: HHOOK) -> BOOL;
    fn RegisterRawInputDevices(d: *const RAWINPUTDEVICE, n: u32, size: u32) -> BOOL;
    fn GetRawInputData(h: HANDLE, cmd: u32, data: *mut c_void, size: *mut u32, header: u32) -> u32;
    fn GetRawInputDeviceInfoW(dev: HANDLE, cmd: u32, data: *mut c_void, size: *mut u32) -> u32;
    fn GetCursorPos(p: *mut POINT) -> BOOL;
    fn GetAsyncKeyState(vk: i32) -> i16;
    fn RegisterWindowMessageW(name: *const u16) -> u32;
    fn GetClipCursor(rect: *mut RECT) -> BOOL;
    fn SetProcessDpiAwarenessContext(value: *mut c_void) -> BOOL;
    fn ClipCursor(rect: *const RECT) -> BOOL;
    fn DrawTextW(hdc: *mut c_void, text: *const u16, n: i32, rect: *mut RECT, format: u32) -> i32;
    fn DrawIconEx(
        hdc: *mut c_void,
        x: i32,
        y: i32,
        icon: *mut c_void,
        cx: i32,
        cy: i32,
        step: u32,
        brush: *mut c_void,
        flags: u32,
    ) -> BOOL;
    fn SetCursorPos(x: i32, y: i32) -> BOOL;
    fn GetSystemMetrics(i: i32) -> i32;
    fn InvalidateRect(h: HWND, r: *const RECT, erase: BOOL) -> BOOL;
    fn BeginPaint(h: HWND, ps: *mut PAINTSTRUCT) -> *mut c_void;
    fn EndPaint(h: HWND, ps: *const PAINTSTRUCT) -> BOOL;
    fn SetLayeredWindowAttributes(h: HWND, key: u32, alpha: u8, flags: u32) -> BOOL;
    fn LoadIconW(inst: HINSTANCE, name: usize) -> *mut c_void;
    fn CreateIconFromResourceEx(
        bits: *const u8,
        size: u32,
        icon: BOOL,
        version: u32,
        cx: i32,
        cy: i32,
        flags: u32,
    ) -> *mut c_void;
    fn LoadCursorW(inst: HINSTANCE, name: usize) -> *mut c_void;
    fn CreatePopupMenu() -> *mut c_void;
    fn AppendMenuW(menu: *mut c_void, flags: u32, id: usize, text: *const u16) -> BOOL;
    fn TrackPopupMenu(
        menu: *mut c_void,
        flags: u32,
        x: i32,
        y: i32,
        r: i32,
        h: HWND,
        rect: *const RECT,
    ) -> BOOL;
    fn DestroyMenu(menu: *mut c_void) -> BOOL;
    fn SetForegroundWindow(h: HWND) -> BOOL;
    fn GetConsoleWindow() -> HWND;
    fn MessageBoxW(h: HWND, text: *const u16, caption: *const u16, ty: u32) -> i32;
    fn PostMessageW(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> BOOL;
    fn SendMessageTimeoutW(
        h: HWND,
        m: u32,
        w: WPARAM,
        l: LPARAM,
        flags: u32,
        timeout: u32,
        result: *mut usize,
    ) -> LRESULT;
    fn FindWindowW(class: *const u16, name: *const u16) -> HWND;
    fn SetTimer(h: HWND, id: usize, ms: u32, proc: *mut c_void) -> usize;
    fn SetWindowPos(h: HWND, after: HWND, x: i32, y: i32, cx: i32, cy: i32, flags: u32) -> BOOL;
    fn KillTimer(h: HWND, id: usize) -> BOOL;
    fn OpenClipboard(h: HWND) -> BOOL;
    fn EmptyClipboard() -> BOOL;
    fn SetClipboardData(format: u32, mem: HANDLE) -> HANDLE;
    fn CloseClipboard() -> BOOL;
    fn GetDpiForWindow(h: HWND) -> u32;
    fn SystemParametersInfoW(action: u32, param: u32, pv: *mut c_void, winini: u32) -> BOOL;
    fn GetMessageTime() -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> *mut c_void;
    fn FillRect(hdc: *mut c_void, r: *const RECT, brush: *mut c_void) -> i32;
    fn DeleteObject(o: *mut c_void) -> BOOL;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn TextOutW(hdc: *mut c_void, x: i32, y: i32, s: *const u16, n: i32) -> BOOL;
    fn CreateFontW(
        h: i32,
        w: i32,
        esc: i32,
        orient: i32,
        weight: i32,
        italic: u32,
        underline: u32,
        strike: u32,
        charset: u32,
        out_prec: u32,
        clip_prec: u32,
        quality: u32,
        pitch_family: u32,
        face: *const u16,
    ) -> *mut c_void;
    fn SelectObject(hdc: *mut c_void, obj: *mut c_void) -> *mut c_void;
    fn RoundRect(hdc: *mut c_void, l: i32, t: i32, r: i32, b: i32, ew: i32, eh: i32) -> BOOL;
    fn CreatePen(style: i32, width: i32, color: u32) -> *mut c_void;
    fn GetStockObject(which: i32) -> *mut c_void;
    fn SetTextAlign(hdc: *mut c_void, mode: u32) -> u32;
    fn CreateCompatibleDC(hdc: *mut c_void) -> *mut c_void;
    fn DeleteDC(hdc: *mut c_void) -> BOOL;
    fn CreateDIBSection(
        hdc: *mut c_void,
        bmi: *const u8,
        usage: u32,
        bits: *mut *mut c_void,
        section: HANDLE,
        offset: u32,
    ) -> *mut c_void;
    fn BitBlt(
        dst: *mut c_void,
        x: i32,
        y: i32,
        w: i32,
        h: i32,
        src: *mut c_void,
        sx: i32,
        sy: i32,
        rop: u32,
    ) -> BOOL;
    fn SaveDC(hdc: *mut c_void) -> i32;
    fn RestoreDC(hdc: *mut c_void, saved: i32) -> BOOL;
    fn IntersectClipRect(hdc: *mut c_void, l: i32, t: i32, r: i32, b: i32) -> i32;
    fn GetTextExtentPoint32W(hdc: *mut c_void, s: *const u16, n: i32, size: *mut POINT) -> BOOL;
}

#[link(name = "kernel32")]
extern "system" {
    fn GetModuleHandleW(name: *const u16) -> HINSTANCE;
    fn CreateMutexW(attr: *mut c_void, owner: BOOL, name: *const u16) -> HANDLE;
    fn GetLastError() -> u32;
    fn CreateFileW(
        name: *const u16,
        access: u32,
        share: u32,
        sec: *mut c_void,
        disp: u32,
        flags: u32,
        tmpl: HANDLE,
    ) -> HANDLE;
    fn DeviceIoControl(
        dev: HANDLE,
        code: u32,
        inbuf: *mut c_void,
        inlen: u32,
        outbuf: *mut c_void,
        outlen: u32,
        returned: *mut u32,
        overlapped: *mut c_void,
    ) -> BOOL;
    fn CloseHandle(h: HANDLE) -> BOOL;
    fn GetModuleFileNameW(inst: HINSTANCE, buf: *mut u16, size: u32) -> u32;
    fn AttachConsole(pid: u32) -> BOOL;
    fn AllocConsole() -> BOOL;
    fn SetStdHandle(which: i32, h: HANDLE) -> BOOL;
    fn Sleep(ms: u32);
    fn GlobalAlloc(flags: u32, bytes: usize) -> HANDLE;
    fn GlobalLock(mem: HANDLE) -> *mut c_void;
    fn GlobalUnlock(mem: HANDLE) -> BOOL;
    fn GlobalFree(mem: HANDLE) -> HANDLE;
    fn GetSystemTimes(idle: *mut u64, kernel: *mut u64, user: *mut u64) -> BOOL;
    fn GlobalMemoryStatusEx(buf: *mut MEMORYSTATUSEX) -> BOOL;
    fn GetSystemPowerStatus(buf: *mut SYSTEM_POWER_STATUS) -> BOOL;
    fn GetTickCount64() -> u64;
    fn QueryPerformanceCounter(count: *mut i64) -> BOOL;
    fn QueryPerformanceFrequency(freq: *mut i64) -> BOOL;
    fn CreateProcessW(
        app: *const u16,
        cmd: *mut u16,
        proc_attr: *mut c_void,
        thread_attr: *mut c_void,
        inherit: BOOL,
        flags: u32,
        env: *mut c_void,
        dir: *const u16,
        startup: *mut STARTUPINFOW,
        info: *mut PROCESS_INFORMATION,
    ) -> BOOL;
}

#[repr(C)]
struct STARTUPINFOW {
    cb: u32,
    reserved: *mut u16,
    desktop: *mut u16,
    title: *mut u16,
    x: u32,
    y: u32,
    x_size: u32,
    y_size: u32,
    x_count_chars: u32,
    y_count_chars: u32,
    fill_attribute: u32,
    flags: u32,
    show_window: u16,
    reserved2_count: u16,
    reserved2: *mut u8,
    std_input: HANDLE,
    std_output: HANDLE,
    std_error: HANDLE,
}

#[repr(C)]
struct PROCESS_INFORMATION {
    process: HANDLE,
    thread: HANDLE,
    process_id: u32,
    thread_id: u32,
}

#[link(name = "shell32")]
extern "system" {
    fn Shell_NotifyIconW(msg: u32, data: *mut NOTIFYICONDATAW) -> BOOL;
    fn SHChangeNotify(event: i32, flags: u32, item1: *const c_void, item2: *const c_void);
    fn SetCurrentProcessExplicitAppUserModelID(app_id: *const u16) -> i32;
}

/// AppUserModelID shared by the process and the Start Menu shortcut.
/// Without it on the .lnk, Windows Search treats the shortcut as a
/// plain file link: it may not surface as an app, and taskbar
/// grouping/pinning does not match the running tray process.
pub const APP_USER_MODEL_ID: &str = "AbelPrasad.NoPilot";

#[link(name = "hid")]
extern "system" {
    fn HidP_GetCaps(preparsed: *const c_void, caps: *mut HIDP_CAPS) -> i32;
    fn HidP_GetValueCaps(
        ty: u32,
        caps: *mut HIDP_VALUE_CAPS,
        len: *mut u16,
        preparsed: *const c_void,
    ) -> i32;
    fn HidP_GetUsages(
        ty: u32,
        page: u16,
        link: u16,
        usages: *mut u16,
        len: *mut u32,
        preparsed: *const c_void,
        report: *mut u8,
        report_len: u32,
    ) -> i32;
    fn HidP_GetUsageValue(
        ty: u32,
        page: u16,
        link: u16,
        usage: u16,
        value: *mut u32,
        preparsed: *const c_void,
        report: *mut u8,
        len: u32,
    ) -> i32;
}

#[link(name = "ole32")]
extern "system" {
    fn CoInitializeEx(reserved: *mut c_void, model: u32) -> i32;
    fn CoCreateInstance(
        clsid: *const [u8; 16],
        outer: *mut c_void,
        ctx: u32,
        iid: *const [u8; 16],
        out: *mut *mut c_void,
    ) -> i32;
    fn CoTaskMemFree(p: *mut c_void);
    fn PropVariantClear(v: *mut u8) -> i32;
    fn CoSetProxyBlanket(
        proxy: *mut c_void,
        authn_svc: u32,
        authz_svc: u32,
        server_principal: *mut u16,
        authn_level: u32,
        imp_level: u32,
        auth_info: *mut c_void,
        capabilities: u32,
    ) -> i32;
}

#[link(name = "oleaut32")]
extern "system" {
    fn SysAllocString(s: *const u16) -> *mut u16;
    fn SysFreeString(s: *mut u16);
    fn VariantClear(v: *mut Variant) -> i32;
}

#[link(name = "dwmapi")]
extern "system" {
    fn DwmSetWindowAttribute(h: HWND, attr: u32, val: *const c_void, size: u32) -> i32;
}

#[link(name = "advapi32")]
extern "system" {
    fn RegSetValueExW(
        key: *mut c_void,
        name: *const u16,
        r: u32,
        ty: u32,
        data: *const u8,
        len: u32,
    ) -> i32;
    fn RegDeleteValueW(key: *mut c_void, name: *const u16) -> i32;
    fn RegOpenKeyExW(
        key: *mut c_void,
        sub: *const u16,
        opts: u32,
        access: u32,
        out: *mut *mut c_void,
    ) -> i32;
    fn RegCloseKey(key: *mut c_void) -> i32;
    fn RegQueryValueExW(
        key: *mut c_void,
        name: *const u16,
        r: *mut u32,
        ty: *mut u32,
        data: *mut u8,
        len: *mut u32,
    ) -> i32;
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn guid(d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> [u8; 16] {
    let mut g = [0u8; 16];
    g[0..4].copy_from_slice(&d1.to_le_bytes());
    g[4..6].copy_from_slice(&d2.to_le_bytes());
    g[6..8].copy_from_slice(&d3.to_le_bytes());
    g[8..16].copy_from_slice(&d4);
    g
}

// ---------- volume: IAudioEndpointVolume, manual COM vtable ----------
//
// The Windows volume slider controls the eMultimedia default render
// endpoint. eConsole can point at a different device (headset vs
// speakers), which makes SetMasterVolumeLevelScalar "succeed" on a
// device nobody hears. Always use eMultimedia here; probe prints both
// roles so a divergence is visible instead of silent.

const E_RENDER: u32 = 0;
const E_CONSOLE: u32 = 0;
const E_MULTIMEDIA: u32 = 1;

// Core Audio GUIDs, exact bytes from mmdeviceapi.h / endpointvolume.h.
// One wrong byte here is E_NOINTERFACE (0x80004002) at CoCreateInstance
// with every later step never attempted: IID_IMMDeviceEnumerator is
// {A95664D2-9614-4F35-A746-DE8DB63617E6}, A746 not A74D. The byte
// arrays are asserted in tests so a typo cannot ship silently again.
const CLSID_MMDEVICE_ENUMERATOR: [u8; 16] = [
    0x95, 0x03, 0xDE, 0xBC, 0x2F, 0xE5, 0x7C, 0x46, 0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E,
];
const IID_IMMDEVICE_ENUMERATOR: [u8; 16] = [
    0xD2, 0x64, 0x56, 0xA9, 0x14, 0x96, 0x35, 0x4F, 0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6,
];
const IID_IAUDIO_ENDPOINT_VOLUME: [u8; 16] = [
    0x82, 0x2C, 0xDF, 0x5C, 0x1E, 0x84, 0x46, 0x45, 0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A,
];
/// CLSCTX_ALL. Microsoft's Core Audio samples activate with this; a
/// narrower context can fail Activate on some builds, which reads as
/// "overlay moves, volume does not".
const CLSCTX_ALL: u32 = 0x17;

unsafe fn com_call(obj: *mut c_void, index: usize) -> *mut c_void {
    let vtbl = *(obj as *const *const *mut c_void);
    *vtbl.add(index)
}

unsafe fn release(obj: *mut c_void) {
    if !obj.is_null() {
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;
        let f: Release = std::mem::transmute(com_call(obj, 2));
        f(obj);
    }
}

/// One COM step's HRESULT, kept so probe can name the failing step
/// instead of the overlay moving while nothing changes.
/// Sentinel for a COM step that was never attempted because an
/// earlier step failed. Printing the default 0 there read as
/// "default=success activate=success get=success" next to a failed
/// create, which sent diagnosis in the wrong direction.
const HR_NOT_ATTEMPTED: i32 = i32::MIN;

fn hr_text(hr: i32) -> String {
    if hr == HR_NOT_ATTEMPTED {
        "not-attempted".to_string()
    } else {
        format!("0x{:08X}", hr as u32)
    }
}

struct VolDiag {
    role: u32,
    hr_create: i32,
    hr_default: i32,
    hr_activate: i32,
    hr_get: i32,
    hr_mute: i32,
    level: Option<f32>,
    muted: Option<bool>,
    device_id: String,
    friendly_name: String,
    step: Option<(u32, u32)>,
}

impl Default for VolDiag {
    fn default() -> Self {
        Self {
            role: 0,
            hr_create: HR_NOT_ATTEMPTED,
            hr_default: HR_NOT_ATTEMPTED,
            hr_activate: HR_NOT_ATTEMPTED,
            hr_get: HR_NOT_ATTEMPTED,
            hr_mute: HR_NOT_ATTEMPTED,
            level: None,
            muted: None,
            device_id: String::new(),
            friendly_name: String::new(),
            step: None,
        }
    }
}

/// PKEY_Device_FriendlyName via IPropertyStore, so probe/selftest can
/// say "Speakers (Realtek...)" instead of an opaque endpoint GUID.
/// Empty string on any failure; diagnostics only, never fatal.
unsafe fn device_friendly_name(device: *mut c_void) -> String {
    // IMMDevice::OpenPropertyStore(STGM_READ=0, &store) vtable 4
    type OpenStore = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
    let f: OpenStore = std::mem::transmute(com_call(device, 4));
    let mut store: *mut c_void = null_mut();
    if f(device, 0, &mut store) < 0 || store.is_null() {
        return String::new();
    }
    // PROPERTYKEY { fmtid, pid }; PKEY_Device_FriendlyName pid 14.
    let fmtid = guid(
        0xA45C254E,
        0xDF1C,
        0x4EFD,
        [0x80, 0x20, 0x67, 0xD1, 0x46, 0xA8, 0x50, 0xE0],
    );
    let mut key = [0u8; 20];
    key[0..16].copy_from_slice(&fmtid);
    key[16..20].copy_from_slice(&14u32.to_le_bytes());
    // IPropertyStore::GetValue(&key, &PROPVARIANT) vtable 5.
    // PROPVARIANT is 24 bytes: vt u16 at 0, value pointer at 8.
    type GetValue = unsafe extern "system" fn(*mut c_void, *const u8, *mut u8) -> i32;
    let f: GetValue = std::mem::transmute(com_call(store, 5));
    let mut variant = [0u8; 24];
    let mut name = String::new();
    if f(store, key.as_ptr(), variant.as_mut_ptr()) >= 0 {
        let vt = u16::from_le_bytes([variant[0], variant[1]]);
        if vt == 31 {
            // VT_LPWSTR
            let ptr = usize::from_le_bytes(variant[8..16].try_into().unwrap()) as *const u16;
            if !ptr.is_null() {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 256 {
                    len += 1;
                }
                name = String::from_utf16_lossy(std::slice::from_raw_parts(ptr, len));
            }
        }
        PropVariantClear(variant.as_mut_ptr());
    }
    release(store);
    name
}

unsafe fn endpoint_volume(role: u32, diag: &mut VolDiag) -> *mut c_void {
    diag.role = role;
    let mut enumerator: *mut c_void = null_mut();
    diag.hr_create = CoCreateInstance(
        &CLSID_MMDEVICE_ENUMERATOR,
        null_mut(),
        CLSCTX_ALL,
        &IID_IMMDEVICE_ENUMERATOR,
        &mut enumerator,
    );
    if diag.hr_create < 0 {
        return null_mut();
    }
    // IMMDeviceEnumerator::GetDefaultAudioEndpoint(render, role, &device) vtable 4
    type GetDefault = unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32;
    let f: GetDefault = std::mem::transmute(com_call(enumerator, 4));
    let mut device: *mut c_void = null_mut();
    diag.hr_default = f(enumerator, E_RENDER, role, &mut device);
    release(enumerator);
    if diag.hr_default < 0 {
        return null_mut();
    }
    // IMMDevice::GetId(&LPWSTR) vtable 5 (Activate 3, OpenPropertyStore 4,
    // GetId 5, GetState 6), for probe diagnostics.
    type GetId = unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32;
    let f: GetId = std::mem::transmute(com_call(device, 5));
    let mut id: *mut u16 = null_mut();
    if f(device, &mut id) >= 0 && !id.is_null() {
        let mut len = 0usize;
        while *id.add(len) != 0 && len < 512 {
            len += 1;
        }
        diag.device_id = String::from_utf16_lossy(std::slice::from_raw_parts(id, len));
        CoTaskMemFree(id as *mut c_void);
    }
    diag.friendly_name = device_friendly_name(device);
    // IMMDevice::Activate(iid, clsctx, params, &obj) vtable 3
    type Activate = unsafe extern "system" fn(
        *mut c_void,
        *const [u8; 16],
        u32,
        *mut c_void,
        *mut *mut c_void,
    ) -> i32;
    let f: Activate = std::mem::transmute(com_call(device, 3));
    let mut vol: *mut c_void = null_mut();
    diag.hr_activate = f(
        device,
        &IID_IAUDIO_ENDPOINT_VOLUME,
        CLSCTX_ALL,
        null_mut(),
        &mut vol,
    );
    release(device);
    if diag.hr_activate < 0 {
        return null_mut();
    }
    vol
}

fn volume_probe(role: u32) -> VolDiag {
    let mut diag = VolDiag::default();
    unsafe {
        let vol = endpoint_volume(role, &mut diag);
        if vol.is_null() {
            return diag;
        }
        // GetMasterVolumeLevelScalar vtable 9, GetMute vtable 15
        type Get = unsafe extern "system" fn(*mut c_void, *mut f32) -> i32;
        let f: Get = std::mem::transmute(com_call(vol, 9));
        let mut v = 0f32;
        diag.hr_get = f(vol, &mut v);
        if diag.hr_get >= 0 {
            diag.level = Some(v);
        }
        type GetMute = unsafe extern "system" fn(*mut c_void, *mut i32) -> i32;
        let f: GetMute = std::mem::transmute(com_call(vol, 15));
        let mut muted = 0i32;
        diag.hr_mute = f(vol, &mut muted);
        if diag.hr_mute >= 0 {
            diag.muted = Some(muted != 0);
        }
        type StepInfo = unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32) -> i32;
        let f: StepInfo = std::mem::transmute(com_call(vol, 16));
        let (mut step, mut steps) = (0u32, 0u32);
        if f(vol, &mut step, &mut steps) >= 0 {
            diag.step = Some((step, steps));
        }
        release(vol);
    }
    diag
}

fn volume_get() -> Option<f32> {
    volume_probe(E_MULTIMEDIA).level
}

/// Set master volume on one role's endpoint, verified by readback.
/// Some drivers accept SetMasterVolumeLevelScalar and ignore it; when
/// the readback does not move, fall back to VolumeStepUp/Down, which
/// drives the same hardware steps the Windows slider uses. Returns the
/// HRESULT of the failing step so callers can surface it. Unmutes
/// first (best effort: SetMute returns S_FALSE=1 when already
/// unmuted, which is success, never an error): a slider that moves
/// while muted looks broken.
/// Cached IAudioEndpointVolume per role. Creating the enumerator,
/// device, activation, device ID, and friendly name on every
/// percent of a slide was the volume stutter: COM setup cost paid
/// at finger speed. Cache the endpoint, drop it on any failure so
/// the caller's reacquire-and-retry gets a fresh one. Single UI
/// thread only, like the rest of the shell state.
static mut VOL_CACHE: [*mut c_void; 2] = [null_mut(), null_mut()];

unsafe fn cached_endpoint_volume(role: u32) -> (*mut c_void, i32) {
    let slot = &mut *addr_of_mut!(VOL_CACHE);
    let idx = (role as usize).min(1);
    if !slot[idx].is_null() {
        return (slot[idx], 0);
    }
    let mut diag = VolDiag::default();
    let vol = endpoint_volume(role, &mut diag);
    if vol.is_null() {
        let hr = [diag.hr_create, diag.hr_default, diag.hr_activate]
            .into_iter()
            .find(|&hr| hr < 0 && hr != HR_NOT_ATTEMPTED)
            .unwrap_or(-1);
        return (null_mut(), hr);
    }
    slot[idx] = vol;
    (vol, 0)
}

unsafe fn drop_cached_endpoint(role: u32) {
    let slot = &mut *addr_of_mut!(VOL_CACHE);
    let idx = (role as usize).min(1);
    if !slot[idx].is_null() {
        release(slot[idx]);
        slot[idx] = null_mut();
    }
}

fn volume_set_role(role: u32, level: f32) -> i32 {
    let target = level.clamp(0.0, 1.0);
    unsafe {
        let (vol, hr) = cached_endpoint_volume(role);
        if vol.is_null() {
            return hr;
        }
        // SetMute(false) vtable 14
        type SetMute = unsafe extern "system" fn(*mut c_void, i32, *const c_void) -> i32;
        let f: SetMute = std::mem::transmute(com_call(vol, 14));
        f(vol, 0, null());
        // GetVolumeStepInfo vtable 16: current step, total steps.
        // Tolerance for readback: half a hardware step, at least 2%.
        type StepInfo = unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32) -> i32;
        let step_info: StepInfo = std::mem::transmute(com_call(vol, 16));
        let (mut step, mut step_count) = (0u32, 0u32);
        let hr_info = step_info(vol, &mut step, &mut step_count);
        let tolerance = if hr_info >= 0 && step_count > 1 {
            (0.6 / (step_count - 1) as f32).max(0.02)
        } else {
            0.02
        };
        // SetMasterVolumeLevelScalar vtable 7
        type Set = unsafe extern "system" fn(*mut c_void, f32, *const c_void) -> i32;
        let f: Set = std::mem::transmute(com_call(vol, 7));
        let hr = f(vol, target, null());
        if hr < 0 {
            drop_cached_endpoint(role);
            return hr;
        }
        // GetMasterVolumeLevelScalar vtable 9, readback verify.
        type Get = unsafe extern "system" fn(*mut c_void, *mut f32) -> i32;
        let get: Get = std::mem::transmute(com_call(vol, 9));
        let mut readback = -1f32;
        let hr_get = get(vol, &mut readback);
        if hr_get >= 0 && (readback - target).abs() <= tolerance {
            return 0;
        }
        // Scalar set was ignored or landed far off: drive hardware steps.
        if hr_info >= 0 && step_count > 1 {
            let want_step = (target * (step_count - 1) as f32).round() as i32;
            // VolumeStepUp vtable 17, VolumeStepDown vtable 18
            type Step = unsafe extern "system" fn(*mut c_void, *const c_void) -> i32;
            let up: Step = std::mem::transmute(com_call(vol, 17));
            let down: Step = std::mem::transmute(com_call(vol, 18));
            let mut current = step as i32;
            // Re-read step after the scalar attempt; it may have moved.
            let (mut s2, mut c2) = (0u32, 0u32);
            if step_info(vol, &mut s2, &mut c2) >= 0 {
                current = s2 as i32;
            }
            let mut guard = 0;
            while current != want_step && guard < 256 {
                let before = current;
                let hr = if want_step > current {
                    up(vol, null())
                } else {
                    down(vol, null())
                };
                if hr < 0 {
                    drop_cached_endpoint(role);
                    return hr;
                }
                // Confirm the index actually moved; a driver that
                // accepts steps and ignores them must not loop or
                // report success.
                let (mut s3, mut c3) = (0u32, 0u32);
                if step_info(vol, &mut s3, &mut c3) >= 0 {
                    current = s3 as i32;
                    if current == before {
                        break;
                    }
                } else {
                    current += if want_step > current { 1 } else { -1 };
                }
                guard += 1;
            }
            let mut readback = -1f32;
            if get(vol, &mut readback) >= 0 && (readback - target).abs() <= tolerance {
                return 0;
            }
        }
        drop_cached_endpoint(role);
        // Set accepted but readback never moved: report E_FAIL so the
        // caller tries the next strategy instead of pretending.
        0x8000_4005u32 as i32
    }
}

const WM_APPCOMMAND: u32 = 0x0319;
const APPCOMMAND_VOLUME_DOWN: isize = 9;
const APPCOMMAND_VOLUME_UP: isize = 10;

/// Last-resort volume move: WM_APPCOMMAND to the shell tray window,
/// the same command media keys produce, without SendInput (the
/// Copilot chord leaves Win+Shift physically held, which can change
/// how injected VK_VOLUME keys are handled; APPCOMMAND has no such
/// problem). Each command moves about 2 points and shows the Windows
/// flyout, so this only runs when endpoint writes already failed.
/// Press count is computed from the current readback and capped, so
/// a wrong-device readback can never run the volume to an extreme.
/// Returns true when a role readback lands near the target.
fn volume_appcommand(target: f32) -> bool {
    let current = match volume_probe(E_MULTIMEDIA)
        .level
        .or_else(|| volume_probe(E_CONSOLE).level)
    {
        Some(v) => v,
        None => return false, // no readback, no blind presses
    };
    let delta = target - current;
    if delta.abs() <= 0.02 {
        return true;
    }
    let presses = ((delta.abs() / 0.02).round() as i32).clamp(1, 50);
    let cmd = if delta > 0.0 {
        APPCOMMAND_VOLUME_UP
    } else {
        APPCOMMAND_VOLUME_DOWN
    };
    unsafe {
        let tray = FindWindowW(wide("Shell_TrayWnd").as_ptr(), null());
        if tray.is_null() {
            return false;
        }
        for _ in 0..presses {
            let mut result = 0usize;
            // SMTO_ABORTIFHUNG = 2; 100 ms cap so a hung shell can
            // never stall the hook thread.
            SendMessageTimeoutW(
                tray,
                WM_APPCOMMAND,
                tray as usize,
                cmd << 16,
                2,
                100,
                &mut result,
            );
        }
        Sleep(50);
    }
    [E_MULTIMEDIA, E_CONSOLE].iter().any(|&role| {
        volume_probe(role)
            .level
            .is_some_and(|v| (v - target).abs() <= 0.03)
    })
}

/// Full volume chain, cheapest first, every step verified by
/// readback: scalar+steps on eMultimedia, same on eConsole when it
/// is a different device (role defaults can diverge, and the Windows
/// flyout follows the console device), one reacquire-and-retry for a
/// just-invalidated endpoint, then shell APPCOMMAND. Returns 0 only
/// when a readback proves the level moved; otherwise the last
/// HRESULT, and the overlay snaps back to the real level.
fn volume_set(level: f32) -> i32 {
    let hr = volume_set_role(E_MULTIMEDIA, level);
    if hr >= 0 {
        return 0;
    }
    let multi = volume_probe(E_MULTIMEDIA);
    let console = volume_probe(E_CONSOLE);
    if !console.device_id.is_empty()
        && console.device_id != multi.device_id
        && volume_set_role(E_CONSOLE, level) >= 0
    {
        return 0;
    }
    // Endpoint may have been invalidated mid-gesture (sleep, BT
    // switch): reacquire once before giving up on COM.
    if volume_set_role(E_MULTIMEDIA, level) >= 0 {
        return 0;
    }
    if volume_appcommand(level.clamp(0.0, 1.0)) {
        return 0;
    }
    hr
}

/// Probe: every active render endpoint with level/mute, so a default
/// role pointing at an unexpected device is visible in one paste.
fn probe_audio_endpoints() {
    unsafe {
        let mut enumerator: *mut c_void = null_mut();
        if CoCreateInstance(
            &CLSID_MMDEVICE_ENUMERATOR,
            null_mut(),
            CLSCTX_ALL,
            &IID_IMMDEVICE_ENUMERATOR,
            &mut enumerator,
        ) < 0
        {
            println!("audio endpoints: enumerator create failed");
            return;
        }
        // EnumAudioEndpoints vtable 3, DEVICE_STATE_ACTIVE = 1
        type EnumEndpoints =
            unsafe extern "system" fn(*mut c_void, u32, u32, *mut *mut c_void) -> i32;
        let f: EnumEndpoints = std::mem::transmute(com_call(enumerator, 3));
        let mut collection: *mut c_void = null_mut();
        let hr = f(enumerator, E_RENDER, 1, &mut collection);
        release(enumerator);
        if hr < 0 {
            println!("audio endpoints: EnumAudioEndpoints hr=0x{:08X}", hr as u32);
            return;
        }
        // IMMDeviceCollection::GetCount vtable 3, GetItem vtable 4
        type GetCount = unsafe extern "system" fn(*mut c_void, *mut u32) -> i32;
        let f: GetCount = std::mem::transmute(com_call(collection, 3));
        let mut count = 0u32;
        f(collection, &mut count);
        println!("audio endpoints: {count} active render");
        type GetItem = unsafe extern "system" fn(*mut c_void, u32, *mut *mut c_void) -> i32;
        let get_item: GetItem = std::mem::transmute(com_call(collection, 4));
        for i in 0..count {
            let mut device: *mut c_void = null_mut();
            if get_item(collection, i, &mut device) < 0 {
                continue;
            }
            // GetId vtable 5, GetState vtable 6, Activate vtable 3
            type GetId = unsafe extern "system" fn(*mut c_void, *mut *mut u16) -> i32;
            let f: GetId = std::mem::transmute(com_call(device, 5));
            let mut id: *mut u16 = null_mut();
            let mut id_text = String::new();
            if f(device, &mut id) >= 0 && !id.is_null() {
                let mut len = 0usize;
                while *id.add(len) != 0 && len < 512 {
                    len += 1;
                }
                id_text = String::from_utf16_lossy(std::slice::from_raw_parts(id, len));
                CoTaskMemFree(id as *mut c_void);
            }
            type Activate = unsafe extern "system" fn(
                *mut c_void,
                *const [u8; 16],
                u32,
                *mut c_void,
                *mut *mut c_void,
            ) -> i32;
            let f: Activate = std::mem::transmute(com_call(device, 3));
            let mut vol: *mut c_void = null_mut();
            let hr = f(
                device,
                &IID_IAUDIO_ENDPOINT_VOLUME,
                CLSCTX_ALL,
                null_mut(),
                &mut vol,
            );
            let mut level_text = format!("activate hr=0x{:08X}", hr as u32);
            if hr >= 0 {
                type Get = unsafe extern "system" fn(*mut c_void, *mut f32) -> i32;
                let get: Get = std::mem::transmute(com_call(vol, 9));
                let mut v = 0f32;
                if get(vol, &mut v) >= 0 {
                    level_text = format!("{:.0}%", v * 100.0);
                }
                type StepInfo = unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32) -> i32;
                let f: StepInfo = std::mem::transmute(com_call(vol, 16));
                let (mut step, mut steps) = (0u32, 0u32);
                if f(vol, &mut step, &mut steps) >= 0 {
                    level_text += &format!(" step {step}/{steps}");
                }
                release(vol);
            }
            let name = device_friendly_name(device);
            println!("  [{i}] {level_text} {name} {id_text}");
            release(device);
        }
        release(collection);
    }
}

// ---------- system stats (sampled only while overlay visible) ----------
//
// Compact row in the armed overlay: CPU, RAM, battery, WiFi.
// Compact overlay only: no expanded detail rows.
// Sampling happens on arm and at most once a second while armed
// (timer exists only while armed); idle cost stays zero. No
// threads, no polling, raw Win32 + WLAN API.

#[repr(C)]
struct MEMORYSTATUSEX {
    length: u32,
    memory_load: u32,
    total_phys: u64,
    avail_phys: u64,
    total_page_file: u64,
    avail_page_file: u64,
    total_virtual: u64,
    avail_virtual: u64,
    avail_extended_virtual: u64,
}

#[repr(C)]
struct SYSTEM_POWER_STATUS {
    ac_line_status: u8,
    battery_flag: u8,
    battery_life_percent: u8,
    system_status_flag: u8,
    battery_life_time: u32,
    battery_full_life_time: u32,
}

#[link(name = "wlanapi")]
extern "system" {
    fn WlanOpenHandle(
        version: u32,
        reserved: *mut c_void,
        negotiated: *mut u32,
        handle: *mut HANDLE,
    ) -> u32;
    fn WlanCloseHandle(handle: HANDLE, reserved: *mut c_void) -> u32;
    fn WlanEnumInterfaces(handle: HANDLE, reserved: *mut c_void, list: *mut *mut c_void) -> u32;
    fn WlanQueryInterface(
        handle: HANDLE,
        guid: *const u8,
        opcode: u32,
        reserved: *mut c_void,
        size: *mut u32,
        data: *mut *mut c_void,
        value_type: *mut u32,
    ) -> u32;
    fn WlanFreeMemory(mem: *mut c_void);
}

#[derive(Clone, Default)]
struct Stats {
    cpu_pct: Option<u32>,
    ram_pct: u32,
    battery_pct: Option<u8>,
    plugged: bool,
    charging: bool,
    wifi_ssid: String,
    wifi_signal: Option<u32>,
    bluetooth: String,
    uptime_ms: u64,
}

fn wifi_current() -> (String, Option<u32>) {
    unsafe {
        let mut negotiated = 0u32;
        let mut handle: HANDLE = null_mut();
        if WlanOpenHandle(2, null_mut(), &mut negotiated, &mut handle) != 0 {
            return (String::new(), None);
        }
        let mut list: *mut c_void = null_mut();
        let mut result = (String::new(), None);
        if WlanEnumInterfaces(handle, null_mut(), &mut list) == 0 && !list.is_null() {
            let count = *(list as *const u32) as usize;
            // WLAN_INTERFACE_INFO: GUID(16) + description[256]u16 + state u32
            let info_size = 16 + 512 + 4;
            for i in 0..count.min(8) {
                let info = (list as *const u8).add(8 + i * info_size);
                let state = *(info.add(16 + 512) as *const u32);
                if state != 1 {
                    continue; // wlan_interface_state_connected
                }
                let mut size = 0u32;
                let mut data: *mut c_void = null_mut();
                // wlan_intf_opcode_current_connection = 7
                if WlanQueryInterface(
                    handle,
                    info,
                    7,
                    null_mut(),
                    &mut size,
                    &mut data,
                    null_mut(),
                ) == 0
                    && !data.is_null()
                {
                    // WLAN_CONNECTION_ATTRIBUTES: state u32, mode u32,
                    // profile[256]u16, then association attributes:
                    // SSID {len u32, bytes[32]}, bss type u32, MAC[6],
                    // phy type u32, phy index u32, signal quality u32.
                    let assoc = (data as *const u8).add(8 + 512);
                    let ssid_len = (*(assoc as *const u32) as usize).min(32);
                    let ssid =
                        String::from_utf8_lossy(std::slice::from_raw_parts(assoc.add(4), ssid_len))
                            .to_string();
                    let signal = *(assoc.add(4 + 32 + 4 + 6 + 2 + 4 + 4) as *const u32);
                    result = (ssid, Some(signal.min(100)));
                    WlanFreeMemory(data);
                    break;
                }
            }
            WlanFreeMemory(list);
        }
        WlanCloseHandle(handle, null_mut());
        result
    }
}

// ---------- bluetooth: connected device label ----------

#[repr(C)]
struct BtFindRadioParams {
    size: u32,
}

#[repr(C)]
struct BtDeviceSearchParams {
    size: u32,
    return_authenticated: i32,
    return_remembered: i32,
    return_unknown: i32,
    return_connected: i32,
    issue_inquiry: i32,
    timeout_multiplier: u8,
    radio: HANDLE,
}

#[repr(C)]
struct BtDeviceInfo {
    size: u32,
    address: u64,
    class_of_device: u32,
    connected: i32,
    remembered: i32,
    authenticated: i32,
    last_seen: [u16; 8],
    last_used: [u16; 8],
    name: [u16; 248],
}

#[link(name = "bthprops")]
extern "system" {
    fn BluetoothFindFirstRadio(params: *const BtFindRadioParams, radio: *mut HANDLE) -> HANDLE;
    fn BluetoothFindRadioClose(find: HANDLE) -> BOOL;
    fn BluetoothFindFirstDevice(
        params: *const BtDeviceSearchParams,
        info: *mut BtDeviceInfo,
    ) -> HANDLE;
    fn BluetoothFindNextDevice(find: HANDLE, info: *mut BtDeviceInfo) -> BOOL;
    fn BluetoothFindDeviceClose(find: HANDLE) -> BOOL;
}

/// Bottom-row Bluetooth label: connected device name, "N devices",
/// "Bluetooth" when the radio is on with nothing connected, or
/// "No BT" with no radio. No inquiry: remembered/connected only,
/// so this never scans the air. Caller throttles to 5s.
fn bluetooth_label() -> String {
    unsafe {
        let params = BtFindRadioParams {
            size: std::mem::size_of::<BtFindRadioParams>() as u32,
        };
        let mut radio: HANDLE = null_mut();
        let find_radio = BluetoothFindFirstRadio(&params, &mut radio);
        if find_radio.is_null() {
            return "No BT".to_string();
        }
        let search = BtDeviceSearchParams {
            size: std::mem::size_of::<BtDeviceSearchParams>() as u32,
            return_authenticated: 1,
            return_remembered: 1,
            return_unknown: 0,
            return_connected: 1,
            issue_inquiry: 0,
            timeout_multiplier: 0,
            radio,
        };
        let mut info: BtDeviceInfo = std::mem::zeroed();
        info.size = std::mem::size_of::<BtDeviceInfo>() as u32;
        let mut connected: Vec<String> = Vec::new();
        let find = BluetoothFindFirstDevice(&search, &mut info);
        if !find.is_null() {
            loop {
                if info.connected != 0 {
                    let end = info
                        .name
                        .iter()
                        .position(|c| *c == 0)
                        .unwrap_or(info.name.len());
                    let name = String::from_utf16_lossy(&info.name[..end])
                        .trim()
                        .to_string();
                    connected.push(if name.is_empty() {
                        "Bluetooth".to_string()
                    } else {
                        name
                    });
                }
                info = std::mem::zeroed();
                info.size = std::mem::size_of::<BtDeviceInfo>() as u32;
                if BluetoothFindNextDevice(find, &mut info) == 0 {
                    break;
                }
            }
            BluetoothFindDeviceClose(find);
        }
        if !radio.is_null() {
            CloseHandle(radio);
        }
        BluetoothFindRadioClose(find_radio);
        match connected.len() {
            0 => "Bluetooth".to_string(),
            1 => connected.into_iter().next().unwrap(),
            n => format!("{n} devices"),
        }
    }
}

// ---------- brightness: LCD IOCTL first, WMI fallback ----------
//
// IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS is obsolete since Vista; Microsoft
// says user-mode brightness goes through WMI WmiMonitorBrightnessMethods.
// The IOCTL still works on many panels but fails silently on others, and
// opening \\.\LCD with GENERIC_WRITE can be denied where a zero-access
// open succeeds (the IOCTLs are FILE_ANY_ACCESS). So: try access modes
// in order, verify by reading back, and fall back to WMI when the IOCTL
// path errors or the readback does not move. Nothing fails silent:
// probe prints every step; failures log to %APPDATA%, overlay stays clean.

const IOCTL_VIDEO_QUERY_SUPPORTED_BRIGHTNESS: u32 = 0x0023_0494;
const IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS: u32 = 0x0023_0498;
const IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS: u32 = 0x0023_049C;
const GENERIC_READ: u32 = 0x8000_0000;
const GENERIC_WRITE: u32 = 0x4000_0000;

#[derive(Default)]
struct BriDiag {
    access: u32,
    open_error: u32,
    supported: Vec<u8>,
    query: Option<(u8, u8, u8)>, // policy, ac, dc
    query_error: u32,
    wmi_current: Option<u8>,
    wmi_error: String,
}

/// Open \\.\LCD, trying access modes that different drivers accept.
/// Returns (handle, access used, last error). Handle is -1 on failure.
fn lcd() -> (HANDLE, u32, u32) {
    let mut last_error = 0u32;
    for access in [GENERIC_READ | GENERIC_WRITE, 0, GENERIC_READ] {
        let dev = unsafe {
            CreateFileW(
                wide(r"\\.\LCD").as_ptr(),
                access,
                0x1 | 0x2, // FILE_SHARE_READ | WRITE
                null_mut(),
                3, // OPEN_EXISTING
                0,
                null_mut(),
            )
        };
        if dev as isize != -1 {
            return (dev, access, 0);
        }
        last_error = unsafe { GetLastError() };
    }
    (-1isize as HANDLE, 0, last_error)
}

fn brightness_query_ioctl(diag: &mut BriDiag) -> Option<(u8, u8, u8)> {
    let (dev, access, open_error) = lcd();
    diag.access = access;
    diag.open_error = open_error;
    if dev as isize == -1 {
        return None;
    }
    unsafe {
        let mut buf = [0u8; 256];
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            dev,
            IOCTL_VIDEO_QUERY_SUPPORTED_BRIGHTNESS,
            null_mut(),
            0,
            buf.as_mut_ptr() as *mut c_void,
            buf.len() as u32,
            &mut returned,
            null_mut(),
        );
        if ok != 0 {
            diag.supported = buf[..(returned as usize).min(buf.len())].to_vec();
        }
        // DISPLAY_BRIGHTNESS { policy, ac, dc }
        let mut out = [0u8; 3];
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            dev,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            null_mut(),
            0,
            out.as_mut_ptr() as *mut c_void,
            3,
            &mut returned,
            null_mut(),
        );
        if ok == 0 {
            diag.query_error = GetLastError();
        }
        CloseHandle(dev);
        if ok != 0 {
            diag.query = Some((out[0], out[1], out[2]));
        }
        diag.query
    }
}

fn snap_supported(supported: &[u8], want_pct: i32) -> u8 {
    if supported.is_empty() {
        want_pct.clamp(0, 100) as u8
    } else {
        *supported
            .iter()
            .min_by_key(|&&v| (v as i32 - want_pct).abs())
            .unwrap()
    }
}

/// Cached LCD handle + supported levels. The old path paid three
/// CreateFile opens and five IOCTLs per percent of a slide
/// (query supported, set, query verify), which is the brightness
/// stutter. Fast path: one set IOCTL + one verify query on the
/// cached handle. Cache drops on any error so the next call
/// reopens and re-queries. Single UI thread only.
static mut LCD_CACHE: HANDLE = null_mut();
static mut LCD_SUPPORTED: Vec<u8> = Vec::new();

unsafe fn lcd_cached() -> Result<HANDLE, u32> {
    let handle = &mut *addr_of_mut!(LCD_CACHE);
    if !handle.is_null() && *handle as isize != -1 {
        return Ok(*handle);
    }
    let mut diag = BriDiag::default();
    let _ = brightness_query_ioctl(&mut diag);
    if diag.open_error != 0 {
        return Err(diag.open_error);
    }
    *addr_of_mut!(LCD_SUPPORTED) = diag.supported;
    let (dev, _, open_error) = lcd();
    if dev as isize == -1 {
        return Err(open_error);
    }
    *handle = dev;
    Ok(dev)
}

unsafe fn lcd_drop_cache() {
    let handle = &mut *addr_of_mut!(LCD_CACHE);
    if !handle.is_null() && *handle as isize != -1 {
        CloseHandle(*handle);
    }
    *handle = null_mut();
    (*addr_of_mut!(LCD_SUPPORTED)).clear();
}

/// IOCTL set + readback verify. Ok(true) = level confirmed moved.
fn brightness_set_ioctl(pct: i32) -> Result<bool, u32> {
    unsafe {
        let dev = lcd_cached()?;
        let supported = (*addr_of_mut!(LCD_SUPPORTED)).clone();
        let value = snap_supported(&supported, pct);
        let input = [3u8, value, value]; // DISPLAYPOLICY_BOTH
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            dev,
            IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
            input.as_ptr() as *mut c_void,
            3,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        );
        if ok == 0 {
            let err = GetLastError();
            lcd_drop_cache();
            return Err(err);
        }
        // Verify with tolerance: some drivers accept the IOCTL and
        // ignore it, but others report a nearby supported level or
        // lag a step behind while sliding. Exact-match readback
        // produced intermittent false failures while brightness
        // visibly moved. Within one supported step (or 6 points)
        // counts as confirmed.
        let step = supported
            .windows(2)
            .map(|w| (w[1] as i32 - w[0] as i32).abs())
            .max()
            .unwrap_or(0);
        let tolerance = step.max(6);
        let mut out = [0u8; 3];
        let mut returned = 0u32;
        let ok = DeviceIoControl(
            dev,
            IOCTL_VIDEO_QUERY_DISPLAY_BRIGHTNESS,
            null_mut(),
            0,
            out.as_mut_ptr() as *mut c_void,
            3,
            &mut returned,
            null_mut(),
        );
        if ok == 0 {
            lcd_drop_cache();
            return Ok(false);
        }
        Ok((out[1] as i32 - value as i32).abs() <= tolerance
            || (out[2] as i32 - value as i32).abs() <= tolerance)
    }
}

// ----- WMI brightness (WmiMonitorBrightnessMethods.WmiSetBrightness) -----
// Manual COM, cached services + instance path so a slide does not
// reconnect per percent. Single UI thread only, like the rest of State.

#[repr(C)]
#[derive(Clone, Copy)]
struct Variant {
    vt: u16,
    reserved: [u16; 3],
    val: [u8; 16],
}

impl Variant {
    fn ui4(v: u32) -> Self {
        let mut var = Variant {
            vt: 19, // VT_UI4
            reserved: [0; 3],
            val: [0; 16],
        };
        var.val[0..4].copy_from_slice(&v.to_le_bytes());
        var
    }
    fn ui1(v: u8) -> Self {
        let mut var = Variant {
            vt: 17, // VT_UI1
            reserved: [0; 3],
            val: [0; 16],
        };
        var.val[0] = v;
        var
    }
    fn as_u8(&self) -> Option<u8> {
        match self.vt {
            17 => Some(self.val[0]),
            18 => Some(u16::from_le_bytes(self.val[0..2].try_into().ok()?) as u8),
            19 => Some(u32::from_le_bytes(self.val[0..4].try_into().ok()?) as u8),
            3 => Some(i32::from_le_bytes(self.val[0..4].try_into().ok()?) as u8),
            _ => None,
        }
    }
    fn as_bstr(&self) -> Option<String> {
        if self.vt != 8 {
            return None; // VT_BSTR
        }
        let ptr = usize::from_le_bytes(self.val[0..8].try_into().ok()?) as *const u16;
        if ptr.is_null() {
            return None;
        }
        unsafe {
            let mut len = 0usize;
            while *ptr.add(len) != 0 && len < 1024 {
                len += 1;
            }
            Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                ptr, len,
            )))
        }
    }
}

unsafe fn bstr(s: &str) -> *mut u16 {
    SysAllocString(wide(s).as_ptr())
}

/// Connect ROOT\WMI once; cache services, method class, instance path
/// in State. Err names the step and HRESULT for probe.
fn wmi_connect() -> Result<*mut c_void, String> {
    // Called from brightness_get() during State construction, before
    // STATE exists; the cache lives in State, so defer until it does.
    if unsafe { (*addr_of_mut!(STATE)).is_none() } {
        return Err("state not ready".to_string());
    }
    let st = state();
    if !st.wmi_services.is_null() {
        return Ok(st.wmi_services);
    }
    unsafe {
        // CLSID_WbemLocator / IID_IWbemLocator
        let clsid = guid(
            0x4590F811,
            0x1D3A,
            0x11D0,
            [0x89, 0x1F, 0x00, 0xAA, 0x00, 0x4B, 0x2E, 0x24],
        );
        let iid = guid(
            0xDC12A687,
            0x737F,
            0x11CF,
            [0x88, 0x4D, 0x00, 0xAA, 0x00, 0x4B, 0x2E, 0x24],
        );
        let mut locator: *mut c_void = null_mut();
        let hr = CoCreateInstance(&clsid, null_mut(), 1, &iid, &mut locator);
        if hr < 0 {
            return Err(format!("WbemLocator create hr=0x{:08X}", hr as u32));
        }
        // IWbemLocator::ConnectServer vtable 3
        type Connect = unsafe extern "system" fn(
            *mut c_void,
            *mut u16,
            *mut u16,
            *mut u16,
            *mut u16,
            i32,
            *mut u16,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32;
        let f: Connect = std::mem::transmute(com_call(locator, 3));
        let ns = bstr(r"ROOT\WMI");
        let mut services: *mut c_void = null_mut();
        let hr = f(
            locator,
            ns,
            null_mut(),
            null_mut(),
            null_mut(),
            0,
            null_mut(),
            null_mut(),
            &mut services,
        );
        SysFreeString(ns);
        release(locator);
        if hr < 0 {
            return Err(format!("ConnectServer ROOT\\WMI hr=0x{:08X}", hr as u32));
        }
        // RPC_C_AUTHN_WINNT=10, AUTHZ_NONE=0, AUTHN_LEVEL_CALL=3,
        // IMP_LEVEL_IMPERSONATE=3, EOAC_NONE=0
        CoSetProxyBlanket(services, 10, 0, null_mut(), 3, 3, null_mut(), 0);
        state().wmi_services = services;
        Ok(services)
    }
}

/// First instance of a WMI class via ExecQuery, or an error naming the step.
fn wmi_first_instance(class: &str) -> Result<*mut c_void, String> {
    let services = wmi_connect()?;
    unsafe {
        // IWbemServices::ExecQuery vtable 20
        type ExecQuery = unsafe extern "system" fn(
            *mut c_void,
            *mut u16,
            *mut u16,
            i32,
            *mut c_void,
            *mut *mut c_void,
        ) -> i32;
        let f: ExecQuery = std::mem::transmute(com_call(services, 20));
        let lang = bstr("WQL");
        let query = bstr(&format!("SELECT * FROM {class}"));
        let mut enumerator: *mut c_void = null_mut();
        // WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY
        let hr = f(services, lang, query, 0x30, null_mut(), &mut enumerator);
        SysFreeString(lang);
        SysFreeString(query);
        if hr < 0 {
            return Err(format!("ExecQuery {class} hr=0x{:08X}", hr as u32));
        }
        // IEnumWbemClassObject::Next vtable 4, WBEM_INFINITE timeout
        type Next =
            unsafe extern "system" fn(*mut c_void, i32, u32, *mut *mut c_void, *mut u32) -> i32;
        let f: Next = std::mem::transmute(com_call(enumerator, 4));
        let mut obj: *mut c_void = null_mut();
        let mut returned = 0u32;
        let hr = f(enumerator, -1, 1, &mut obj, &mut returned);
        release(enumerator);
        if hr < 0 || returned == 0 || obj.is_null() {
            return Err(format!(
                "no {class} instance (hr=0x{:08X}, returned={returned})",
                hr as u32
            ));
        }
        Ok(obj)
    }
}

fn wmi_get_u8(obj: *mut c_void, property: &str) -> Option<u8> {
    unsafe {
        // IWbemClassObject::Get vtable 4
        type Get = unsafe extern "system" fn(
            *mut c_void,
            *mut u16,
            i32,
            *mut Variant,
            *mut i32,
            *mut i32,
        ) -> i32;
        let f: Get = std::mem::transmute(com_call(obj, 4));
        let name = bstr(property);
        let mut var = Variant {
            vt: 0,
            reserved: [0; 3],
            val: [0; 16],
        };
        let hr = f(obj, name, 0, &mut var, null_mut(), null_mut());
        SysFreeString(name);
        let value = if hr >= 0 { var.as_u8() } else { None };
        VariantClear(&mut var);
        value
    }
}

fn wmi_brightness_current() -> Result<u8, String> {
    let obj = wmi_first_instance("WmiMonitorBrightness")?;
    let value = wmi_get_u8(obj, "CurrentBrightness");
    unsafe { release(obj) };
    value.ok_or_else(|| "CurrentBrightness missing".to_string())
}

fn wmi_brightness_set(pct: i32) -> Result<(), String> {
    let services = wmi_connect()?;
    unsafe {
        // Instance path, cached after first lookup.
        if state().wmi_path.is_empty() {
            let obj = wmi_first_instance("WmiMonitorBrightnessMethods")?;
            // IWbemClassObject::Get("__PATH") vtable 4
            type Get = unsafe extern "system" fn(
                *mut c_void,
                *mut u16,
                i32,
                *mut Variant,
                *mut i32,
                *mut i32,
            ) -> i32;
            let f: Get = std::mem::transmute(com_call(obj, 4));
            let name = bstr("__PATH");
            let mut var = Variant {
                vt: 0,
                reserved: [0; 3],
                val: [0; 16],
            };
            let hr = f(obj, name, 0, &mut var, null_mut(), null_mut());
            SysFreeString(name);
            let path = if hr >= 0 { var.as_bstr() } else { None };
            VariantClear(&mut var);
            release(obj);
            state().wmi_path =
                path.ok_or_else(|| format!("__PATH missing hr=0x{:08X}", hr as u32))?;
        }
        // Method in-params class, cached: GetObject + GetMethod.
        if state().wmi_method_class.is_null() {
            // IWbemServices::GetObject vtable 6
            type GetObject = unsafe extern "system" fn(
                *mut c_void,
                *mut u16,
                i32,
                *mut c_void,
                *mut *mut c_void,
                *mut *mut c_void,
            ) -> i32;
            let f: GetObject = std::mem::transmute(com_call(services, 6));
            let class_name = bstr("WmiMonitorBrightnessMethods");
            let mut class_obj: *mut c_void = null_mut();
            let hr = f(
                services,
                class_name,
                0,
                null_mut(),
                &mut class_obj,
                null_mut(),
            );
            SysFreeString(class_name);
            if hr < 0 {
                return Err(format!("GetObject methods class hr=0x{:08X}", hr as u32));
            }
            // IWbemClassObject::GetMethod vtable 19
            type GetMethod = unsafe extern "system" fn(
                *mut c_void,
                *mut u16,
                i32,
                *mut *mut c_void,
                *mut *mut c_void,
            ) -> i32;
            let f: GetMethod = std::mem::transmute(com_call(class_obj, 19));
            let method = bstr("WmiSetBrightness");
            let mut in_class: *mut c_void = null_mut();
            let hr = f(class_obj, method, 0, &mut in_class, null_mut());
            SysFreeString(method);
            release(class_obj);
            if hr < 0 {
                return Err(format!("GetMethod WmiSetBrightness hr=0x{:08X}", hr as u32));
            }
            state().wmi_method_class = in_class;
        }
        // SpawnInstance vtable 15, Put vtable 5, ExecMethod vtable 24.
        type Spawn = unsafe extern "system" fn(*mut c_void, i32, *mut *mut c_void) -> i32;
        let f: Spawn = std::mem::transmute(com_call(state().wmi_method_class, 15));
        let mut in_params: *mut c_void = null_mut();
        let hr = f(state().wmi_method_class, 0, &mut in_params);
        if hr < 0 {
            return Err(format!("SpawnInstance hr=0x{:08X}", hr as u32));
        }
        type Put = unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut Variant, i32) -> i32;
        let put: Put = std::mem::transmute(com_call(in_params, 5));
        let timeout_name = bstr("Timeout");
        let mut timeout = Variant::ui4(1);
        let hr1 = put(in_params, timeout_name, 0, &mut timeout, 0);
        SysFreeString(timeout_name);
        let bright_name = bstr("Brightness");
        let mut bright = Variant::ui1(pct.clamp(0, 100) as u8);
        let hr2 = put(in_params, bright_name, 0, &mut bright, 0);
        SysFreeString(bright_name);
        if hr1 < 0 || hr2 < 0 {
            release(in_params);
            return Err(format!(
                "Put params hr=0x{:08X}/0x{:08X}",
                hr1 as u32, hr2 as u32
            ));
        }
        type ExecMethod = unsafe extern "system" fn(
            *mut c_void,
            *mut u16,
            *mut u16,
            i32,
            *mut c_void,
            *mut c_void,
            *mut *mut c_void,
            *mut *mut c_void,
        ) -> i32;
        let f: ExecMethod = std::mem::transmute(com_call(services, 24));
        let path = bstr(&state().wmi_path.clone());
        let method = bstr("WmiSetBrightness");
        let hr = f(
            services,
            path,
            method,
            0,
            null_mut(),
            in_params,
            null_mut(),
            null_mut(),
        );
        SysFreeString(path);
        SysFreeString(method);
        release(in_params);
        if hr < 0 {
            // Cached path/class may be stale after a display change.
            state().wmi_path.clear();
            return Err(format!(
                "ExecMethod WmiSetBrightness hr=0x{:08X}",
                hr as u32
            ));
        }
        Ok(())
    }
}

fn brightness_get() -> Option<f32> {
    let mut diag = BriDiag::default();
    if let Some((policy, ac, dc)) = brightness_query_ioctl(&mut diag) {
        // policy: 1 = AC, 2 = DC, 3 = both
        let level = if policy == 2 { dc } else { ac };
        return Some(level as f32 / 100.0);
    }
    wmi_brightness_current().ok().map(|v| v as f32 / 100.0)
}

/// Set brightness, IOCTL first with readback verify, WMI fallback.
/// Err describes both failures; callers log it, overlay stays clean.
fn brightness_set(level: f32) -> Result<(), String> {
    let pct = (level.clamp(0.0, 1.0) * 100.0).round() as i32;
    match brightness_set_ioctl(pct) {
        Ok(true) => Ok(()),
        // IOCTL accepted but readback unverified: panels lag while
        // sliding, and WMI per-percent is slow and flaky. Accept it;
        // only a hard IOCTL error falls through to WMI. Failures are
        // logged by the caller, never shown in the overlay.
        Ok(false) => Ok(()),
        Err(code) => wmi_brightness_set(pct).map_err(|e| format!("IOCTL error {code}; WMI: {e}")),
    }
}

/// Copy text to the clipboard as CF_UNICODETEXT. Easy paste beats
/// asking anyone to screenshot a terminal.
fn copy_to_clipboard(text: &str) -> bool {
    unsafe {
        if OpenClipboard(null_mut()) == 0 {
            return false;
        }
        EmptyClipboard();
        let wide_text: Vec<u16> = text.encode_utf16().chain([0]).collect();
        let bytes = wide_text.len() * 2;
        let mem = GlobalAlloc(0x0002, bytes); // GMEM_MOVEABLE
        if mem.is_null() {
            CloseClipboard();
            return false;
        }
        let dst = GlobalLock(mem) as *mut u16;
        if dst.is_null() {
            GlobalFree(mem);
            CloseClipboard();
            return false;
        }
        std::ptr::copy_nonoverlapping(wide_text.as_ptr(), dst, wide_text.len());
        GlobalUnlock(mem);
        let ok = !SetClipboardData(13, mem).is_null(); // CF_UNICODETEXT
        if !ok {
            GlobalFree(mem);
        }
        CloseClipboard();
        ok
    }
}

fn appdata_file(name: &str) -> std::path::PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    std::path::PathBuf::from(base).join("nopilot").join(name)
}

/// Record a failed volume set with both roles' readbacks, so the
/// failure is diagnosable after the fact without rerunning anything.
fn log_volume_failure(target: f32, hr: i32) {
    let mut text = format!(
        "NoPilot volume set failed\ntarget {:.0}% hr=0x{:08X}\n",
        target * 100.0,
        hr as u32
    );
    for (label, role) in [("multimedia", E_MULTIMEDIA), ("console", E_CONSOLE)] {
        let d = volume_probe(role);
        text += &format!(
            "{label}: level={:?} muted={:?} step={:?} name={} device={} create={} default={} activate={} get={}\n",
            d.level.map(|v| format!("{:.0}%", v * 100.0)),
            d.muted,
            d.step,
            d.friendly_name,
            d.device_id,
            hr_text(d.hr_create),
            hr_text(d.hr_default),
            hr_text(d.hr_activate),
            hr_text(d.hr_get),
        );
    }
    text += "Run: nopilot selftest (copies a full report to the clipboard)\n";
    let path = appdata_file("last-volume-error.txt");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

/// Record a failed brightness set. Log only: the overlay never
/// shows a failure label for either edge.
fn log_brightness_failure(target: f32, error: &str) {
    let text = format!(
        "NoPilot brightness set failed\ntarget {:.0}% error={error}\nRun: nopilot selftest (copies a full report to the clipboard)\n",
        target * 100.0
    );
    let path = appdata_file("last-brightness-error.txt");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(path, text);
}

/// `nopilot selftest`: one pasteable report. Exercises the real set
/// path on both roles (change, readback, restore), names every
/// endpoint, prints every HRESULT, copies itself to the clipboard
/// and saves to %APPDATA%\\nopilot\\selftest.txt.
pub fn selftest() -> i32 {
    unsafe { CoInitializeEx(null_mut(), 2) };
    let mut out = String::new();
    out += &format!("NoPilot {} selftest\n", env!("CARGO_PKG_VERSION"));
    let mut all_ok = true;
    for (label, role) in [("multimedia", E_MULTIMEDIA), ("console", E_CONSOLE)] {
        let d = volume_probe(role);
        out += &format!(
            "volume {label}: name={} level={:?} muted={:?} step={:?}\n  create={} default={} activate={} get={} device={}\n",
            if d.friendly_name.is_empty() { "(unknown)" } else { &d.friendly_name },
            d.level.map(|v| format!("{:.0}%", v * 100.0)),
            d.muted,
            d.step,
            hr_text(d.hr_create),
            hr_text(d.hr_default),
            hr_text(d.hr_activate),
            hr_text(d.hr_get),
            if d.device_id.is_empty() { "(none)" } else { &d.device_id },
        );
        if let Some(level) = d.level {
            let test = if level <= 0.9 {
                level + 0.1
            } else {
                level - 0.1
            };
            let hr = volume_set_role(role, test);
            let readback = volume_probe(role).level;
            let moved = readback.is_some_and(|v| (v - test).abs() <= 0.03);
            all_ok &= hr >= 0 && moved;
            out += &format!(
                "  set test {:.0}% -> {:.0}%: hr=0x{:08X} readback={:?} {}\n",
                level * 100.0,
                test * 100.0,
                hr as u32,
                readback.map(|v| format!("{:.0}%", v * 100.0)),
                if moved { "OK" } else { "FAILED" },
            );
            let hr = volume_set_role(role, level);
            out += &format!(
                "  restore {:.0}%: hr=0x{:08X} readback={:?}\n",
                level * 100.0,
                hr as u32,
                volume_probe(role)
                    .level
                    .map(|v| format!("{:.0}%", v * 100.0)),
            );
        } else {
            all_ok = false;
            out += "  no level readback: endpoint unavailable\n";
        }
    }
    // Full chain exactly as the slider calls it.
    if let Some(level) = volume_get() {
        let test = if level <= 0.9 {
            level + 0.1
        } else {
            level - 0.1
        };
        let hr = volume_set(test);
        let readback = volume_get();
        let moved = readback.is_some_and(|v| (v - test).abs() <= 0.03);
        all_ok &= hr >= 0 && moved;
        out += &format!(
            "volume chain test {:.0}% -> {:.0}%: hr=0x{:08X} readback={:?} {}\n",
            level * 100.0,
            test * 100.0,
            hr as u32,
            readback.map(|v| format!("{:.0}%", v * 100.0)),
            if moved { "OK" } else { "FAILED" },
        );
        volume_set(level);
        out += &format!(
            "volume chain restore {:.0}%: readback={:?}\n",
            level * 100.0,
            volume_get().map(|v| format!("{:.0}%", v * 100.0)),
        );
    }
    match brightness_get() {
        Some(v) => out += &format!("brightness current: {:.0}%\n", v * 100.0),
        None => out += "brightness current: unavailable\n",
    }
    // Stats accuracy lines: compare against Task Manager.
    unsafe {
        let mut mem = MEMORYSTATUSEX {
            length: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            memory_load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page_file: 0,
            avail_page_file: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_extended_virtual: 0,
        };
        if GlobalMemoryStatusEx(&mut mem) != 0 {
            out += &format!(
                "stats memory: {}% exact ({} / {} MiB used, dwMemoryLoad={})\n",
                nopilot::overlay::ram_pct(mem.total_phys, mem.avail_phys),
                (mem.total_phys - mem.avail_phys) / 1_048_576,
                mem.total_phys / 1_048_576,
                mem.memory_load,
            );
        }
        let mut power = SYSTEM_POWER_STATUS {
            ac_line_status: 255,
            battery_flag: 255,
            battery_life_percent: 255,
            system_status_flag: 0,
            battery_life_time: 0,
            battery_full_life_time: 0,
        };
        if GetSystemPowerStatus(&mut power) != 0 {
            out += &format!(
                "stats battery: {}% plugged={} charging={} flag={}\n",
                power.battery_life_percent,
                power.ac_line_status == 1,
                power.battery_flag & 8 != 0,
                power.battery_flag,
            );
        }
        let (ssid, signal) = wifi_current();
        out += &format!("stats wifi: {ssid:?} signal={signal:?}\n");
        out += &format!("stats bluetooth: {}\n", bluetooth_label());
        out += &format!(
            "stats uptime: {} ({} ms)\n",
            nopilot::overlay::format_uptime(GetTickCount64()),
            GetTickCount64(),
        );
    }
    out += &crate::media::selftest_lines();
    out += &crate::winmap::selftest_lines();
    out += "--- gesture trace ---\n";
    out += &gesture_trace_report();
    out += if all_ok {
        "RESULT: OK\n"
    } else {
        "RESULT: FAILED (paste this whole report)\n"
    };
    print!("{out}");
    let path = appdata_file("selftest.txt");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, &out);
    if copy_to_clipboard(&out) {
        println!("Copied to clipboard. Also saved to {}", path.display());
    } else {
        println!("Saved to {} (clipboard copy failed)", path.display());
    }
    if all_ok {
        0
    } else {
        1
    }
}

/// Probe diagnostics: every step's HRESULT/error, both volume roles,
/// LCD access mode, supported levels, WMI current, plus a same-value
/// set roundtrip on each path so "overlay moves, nothing changes"
/// is diagnosable from one paste.
fn probe_diagnostics() {
    println!("--- NoPilot diagnostics ---");
    for (label, role) in [("console", E_CONSOLE), ("multimedia", E_MULTIMEDIA)] {
        let d = volume_probe(role);
        println!(
            "volume {label}: create={} default={} activate={} get={} level={:?} muted={:?} step={:?} name={} device={}",
            hr_text(d.hr_create),
            hr_text(d.hr_default),
            hr_text(d.hr_activate),
            hr_text(d.hr_get),
            d.level.map(|v| format!("{:.0}%", v * 100.0)),
            d.muted,
            d.step,
            if d.friendly_name.is_empty() {
                "(unknown)"
            } else {
                &d.friendly_name
            },
            if d.device_id.is_empty() { "(none)" } else { &d.device_id }
        );
    }
    probe_audio_endpoints();
    if let Some(level) = volume_get() {
        // Change-and-restore: a same-value set cannot prove the set
        // path moves anything, which is exactly the reported bug.
        let test = if level <= 0.9 {
            level + 0.1
        } else {
            level - 0.1
        };
        let hr = volume_set(test);
        println!(
            "volume set test {:.0}% -> {:.0}%: hr=0x{:08X} readback={:?}",
            level * 100.0,
            test * 100.0,
            hr as u32,
            volume_get().map(|v| format!("{:.0}%", v * 100.0))
        );
        let hr = volume_set(level);
        println!(
            "volume restore {:.0}%: hr=0x{:08X} readback={:?}",
            level * 100.0,
            hr as u32,
            volume_get().map(|v| format!("{:.0}%", v * 100.0))
        );
    }
    let mut diag = BriDiag::default();
    let query = brightness_query_ioctl(&mut diag);
    println!(
        "brightness LCD: access=0x{:08X} open_error={} supported={:?} query={:?} query_error={}",
        diag.access, diag.open_error, diag.supported, query, diag.query_error
    );
    match wmi_brightness_current() {
        Ok(v) => println!("brightness WMI current: {v}%"),
        Err(e) => println!("brightness WMI current failed: {e}"),
    }
    if let Some(level) = brightness_get() {
        let pct = (level * 100.0).round() as i32;
        match brightness_set_ioctl(pct) {
            Ok(verified) => println!("brightness IOCTL same-value set: verified={verified}"),
            Err(code) => println!("brightness IOCTL same-value set: error {code}"),
        }
        match wmi_brightness_set(pct) {
            Ok(()) => println!(
                "brightness WMI same-value set: ok, current={:?}",
                wmi_brightness_current().ok()
            ),
            Err(e) => println!("brightness WMI same-value set failed: {e}"),
        }
    }
    println!("--- end diagnostics ---");
}

// ---------- global state (single UI thread + hooks on same thread) ----------

struct State {
    cfg: Config,
    machine: Machine,
    paused: bool,
    probe: bool,
    main_hwnd: HWND,
    overlay: HWND,
    saved_cursor: POINT,
    brightness: f32,
    volume: f32,
    muted: bool,
    // Interpolated display levels: slab fill lerps toward the real
    // level each 16ms frame so tiny jittery deltas read as smooth
    // motion. Hero percent always shows the real level.
    display_brightness: f32,
    display_volume: f32,
    // Frame coalescing + timing trace (stutter diagnosis).
    last_paint_ms: u64,
    frame_pending: bool,
    paint_frames: u64,
    paint_total_us: u64,
    paint_max_us: u64,
    coalesced_frames: u64,
    last_clip_ms: u64,
    last_trace_slide_ms: u64,
    // Cached GDI fonts + DIB: creating fonts and a DIB section
    // per paint was per-frame allocation at finger speed.
    font_cache: [*mut c_void; 6],
    font_dpi: u32,
    mem_dc: *mut c_void,
    dib: *mut c_void,
    dib_bits: *mut c_void,
    dib_w: u32,
    dib_h: u32,
    // Last percent actually sent to each API; slide events fire far
    // faster than levels change, so identical percents are skipped.
    sent_brightness_pct: i32,
    sent_volume_pct: i32,
    // Edge being slid right now, for overlay emphasis. None = armed idle.
    active_edge: Option<Edge>,
    // System stats, sampled only while the overlay is visible.
    stats: Stats,
    stats_at_ms: u64,
    bt_at_ms: u64,
    cpu_prev: Option<(u64, u64, u64)>, // idle, kernel, user
    // Overlay fade-out step after disarm; 0 = not fading.
    fade_step: u8,
    // Cached WMI connection for the brightness fallback.
    wmi_services: *mut c_void,
    wmi_method_class: *mut c_void,
    wmi_path: String,
    preparsed: Vec<u8>,
    device: HANDLE,
    // Link collections that carry a finger slot (X+Y caps). A PTP
    // report contains every slot at once; parsing only the first
    // X/Y/tip bound the slide to a stale slot across lift/regrab.
    finger_links: Vec<u16>,
    // Bounded gesture trace ring, copied from the tray in one
    // click. Recorded only while armed (or probing).
    trace: std::collections::VecDeque<String>,
    trace_seq: u64,
    // Set when Esc or a screenshot key disarms while the arm key
    // is still physically held: F23 auto-repeat must not re-arm
    // (and re-freeze the cursor) until the key is released.
    arm_suppressed: bool,
    // Now-playing worker, spawned lazily on first arm when the
    // config row is on. Snapshot is plain data from the worker;
    // generation drops stale replies from a previous arm.
    media: Option<crate::media::MediaWorker>,
    media_snapshot: nopilot::now_playing::Snapshot,
    media_generation: u64,
    // Optimistic glyph after a center tap, pending refresh
    // confirmation; revert status if the command fails.
    media_pending: Option<PlaybackStatus>,
    media_revert: Option<PlaybackStatus>,
    media_tap_seq: u64,
    // Tap flash feedback: glyph/row highlight until this tick.
    // Bounded timer clears it; nothing repaints while idle.
    media_flash_until_ms: u64,
    media_flash_ok: bool,
    /// Flick flash direction: 1 next, -1 previous, 0 tap.
    media_flash_dir: i8,
    // Animation clocks, paint-time only. Timers run only while
    // armed and animating, then stop; idle repaints nothing.
    armed_at_ms: u64,
    reduced_motion: bool,
    // Window map tiles, frozen at dwell-open, freed on
    // close/cancel/disarm. Empty means the normal card.
    map_tiles: Vec<crate::winmap::Tile>,
    map_open_at_ms: u64,
    // Overlay hidden by a successful window switch while
    // the key is still held, so the switched window opens
    // unobstructed. The next gesture that needs the card
    // (slider, tap, flick, map) shows it again.
    overlay_hidden_by_switch: bool,
    // Dwell timer armed for this pending center contact
    // (id, start tick); a still finger sends no reports, so
    // the dwell needs a timer, not just contacts.
    dwell_timer_for: Option<(u32, u64)>,
    x_range: (i32, i32),
    y_range: (i32, i32),
    kb_hook: HHOOK,
    mouse_hook: HHOOK,
}

static mut STATE: Option<State> = None;

fn state() -> &'static mut State {
    unsafe { (*addr_of_mut!(STATE)).as_mut().expect("state") }
}

/// Sample compact CPU/memory/battery/WiFi. Called on arm and at most
/// once a second while armed; never while idle.
fn sample_stats(force: bool) {
    let st = state();
    unsafe {
        let now = GetTickCount64();
        if !force && now.saturating_sub(st.stats_at_ms) < 1000 {
            return;
        }
        st.stats_at_ms = now;
        st.stats.uptime_ms = now;
        let (mut idle, mut kernel, mut user) = (0u64, 0u64, 0u64);
        if GetSystemTimes(&mut idle, &mut kernel, &mut user) != 0 {
            // Raw 1s busy percent, no smoothing: the ring shows
            // the measured value, not a lagging average.
            if let Some(prev) = st.cpu_prev {
                if let Some(pct) = nopilot::overlay::cpu_pct(prev, (idle, kernel, user)) {
                    st.stats.cpu_pct = Some(pct);
                }
            }
            st.cpu_prev = Some((idle, kernel, user));
        }
        let mut mem = MEMORYSTATUSEX {
            length: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
            memory_load: 0,
            total_phys: 0,
            avail_phys: 0,
            total_page_file: 0,
            avail_page_file: 0,
            total_virtual: 0,
            avail_virtual: 0,
            avail_extended_virtual: 0,
        };
        if GlobalMemoryStatusEx(&mut mem) != 0 && mem.total_phys > 0 {
            // dwMemoryLoad is documented approximate; compute exact.
            st.stats.ram_pct = nopilot::overlay::ram_pct(mem.total_phys, mem.avail_phys);
        }
        let mut power = SYSTEM_POWER_STATUS {
            ac_line_status: 255,
            battery_flag: 255,
            battery_life_percent: 255,
            system_status_flag: 0,
            battery_life_time: 0,
            battery_full_life_time: 0,
        };
        if GetSystemPowerStatus(&mut power) != 0 {
            st.stats.battery_pct =
                (power.battery_life_percent <= 100).then_some(power.battery_life_percent);
            // Plugged in is not charging: AC line says plugged,
            // battery flag bit 3 (8) says actively charging.
            st.stats.plugged = power.ac_line_status == 1;
            st.stats.charging = power.battery_flag & 8 != 0;
        }
        let (ssid, signal) = wifi_current();
        st.stats.wifi_ssid = ssid;
        st.stats.wifi_signal = signal;
        // Bluetooth enumeration is the slowest sample; 5s throttle
        // even on arm, cached label shows meanwhile.
        if st.bt_at_ms == 0 || now.saturating_sub(st.bt_at_ms) >= 5000 {
            st.bt_at_ms = now;
            st.stats.bluetooth = bluetooth_label();
        }
    }
}

/// Compact overlay only: simple sliders + now-playing row +
/// stats rings, 300x214 (300x254 with the row on, 18 px more
/// while the window map is open), logical px, scaled by
/// window DPI so text never clips.
fn resize_overlay() {
    let st = state();
    if st.overlay.is_null() {
        return;
    }
    let screen_w = unsafe { GetSystemMetrics(0) };
    let dpi = unsafe { GetDpiForWindow(st.overlay) };
    let scale = if dpi == 0 { 1.0 } else { dpi as f32 / 96.0 };
    let w = (300.0 * scale).round() as i32;
    let h = (nopilot::overlay::overlay_h(st.cfg.now_playing, !st.map_tiles.is_empty()) as f32
        * scale)
        .round() as i32;
    unsafe {
        // SWP_NOZORDER | SWP_NOACTIVATE
        SetWindowPos(
            st.overlay,
            null_mut(),
            (screen_w - w) / 2,
            (16.0 * scale).round() as i32,
            w,
            h,
            0x4 | 0x10,
        );
        InvalidateRect(st.overlay, null(), 1);
    }
}

/// Pin the cursor to the saved position and verify the clip
/// actually took. Returns the clip rect Windows reports back.
fn clip_to_saved() -> (bool, RECT) {
    let st = state();
    let clip = RECT {
        left: st.saved_cursor.x,
        top: st.saved_cursor.y,
        right: st.saved_cursor.x + 1,
        bottom: st.saved_cursor.y + 1,
    };
    let ok = unsafe { ClipCursor(&clip) } != 0;
    let mut actual = RECT::default();
    unsafe { GetClipCursor(&mut actual) };
    (ok, actual)
}

/// Frame coalescing: contacts arrive far faster than 60fps and
/// each one used to invalidate the whole overlay (full raster +
/// text). Now at most one paint per 16ms; extra contacts coalesce
/// into the next frame and are counted for the gesture trace.
fn request_frame() {
    let st = state();
    if st.overlay.is_null() {
        return;
    }
    let now = unsafe { GetTickCount64() };
    let since = now.saturating_sub(st.last_paint_ms);
    if since >= 16 {
        st.last_paint_ms = now;
        let moving = step_display_levels();
        unsafe { InvalidateRect(st.overlay, null(), 1) };
        if (moving || animating(st, now)) && !st.frame_pending {
            st.frame_pending = true;
            unsafe { SetTimer(st.overlay, 3, 16, null_mut()) };
        }
    } else {
        st.coalesced_frames += 1;
        if !st.frame_pending {
            st.frame_pending = true;
            unsafe { SetTimer(st.overlay, 3, (16 - since) as u32, null_mut()) };
        }
    }
}

/// One interpolation step toward the real levels. Returns true
/// while still moving. 0.35/frame at 60fps settles in ~100ms:
/// smooths tiny jittery deltas without lagging a fast slide.
fn step_display_levels() -> bool {
    let st = state();
    let mut moving = false;
    for (display, target) in [
        (&mut st.display_brightness, st.brightness),
        (&mut st.display_volume, st.volume),
    ] {
        let diff = target - *display;
        if diff.abs() > 0.001 {
            *display += diff * 0.35;
            moving = true;
        } else {
            *display = target;
        }
    }
    moving
}

/// Windows "show animations" setting (SPI_GETCLIENTAREAANIMATION).
/// Queried once per arm, never polled. If the call fails,
/// animations stay on; the config toggle still works.
fn query_reduced_motion() -> bool {
    let mut enabled: BOOL = 1;
    unsafe {
        SystemParametersInfoW(0x1042, 0, &mut enabled as *mut BOOL as *mut c_void, 0);
    }
    enabled == 0
}

fn animations_on(st: &State) -> bool {
    st.cfg.animations && !st.reduced_motion
}

/// True while a bounded animation still needs frames: arm
/// sweep/fade (300 ms) or tap flash (350 ms), armed only.
fn animating(st: &State, now_ms: u64) -> bool {
    st.machine.armed
        && animations_on(st)
        && (now_ms < st.armed_at_ms + 300
            || now_ms < st.media_flash_until_ms
            || (!st.map_tiles.is_empty() && now_ms < st.map_open_at_ms + 200))
}

/// Keep the 16 ms frame timer alive while animating. It
/// stops itself in the timer handler once static.
fn ensure_anim_timer() {
    let st = state();
    if !st.overlay.is_null() && animating(st, unsafe { GetTickCount64() }) {
        unsafe { SetTimer(st.overlay, 3, 16, null_mut()) };
    }
}

/// Lerp two COLORREFs (0x00BBGGRR) for paint-time fades.
fn lerp_colorref(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let mut out = 0u32;
    for shift in [0, 8, 16] {
        let ca = ((a >> shift) & 0xFF) as f32;
        let cb = ((b >> shift) & 0xFF) as f32;
        out |= ((ca + (cb - ca) * t).round() as u32) << shift;
    }
    out
}

/// Dwell reached: enumerate once, freeze tiles, grow card.
/// Fewer than two windows (or any failure) is fail-closed:
/// normal card, contact locked out, no error surface.
fn open_window_map() {
    let st = state();
    let (tiles, current) = crate::winmap::enumerate(st.cfg.window_map_tiles);
    if tiles.len() < 2 {
        let mut tiles = tiles;
        crate::winmap::free_tiles(&mut tiles);
        let now32 = unsafe { GetTickCount64() } as u32 as u64;
        st.machine.map_failed(now32);
        trace_line("window-map open failed: fewer than two windows".to_string());
        return;
    }
    let title_lens: Vec<usize> = tiles.iter().map(|t| t.title.chars().count()).collect();
    trace_line(format!(
        "window-map open tiles={} current={} title_lens={title_lens:?}",
        tiles.len(),
        current
    ));
    let opened_ms = unsafe { GetTickCount64() } as u32 as u64;
    st.machine.map_opened(tiles.len(), current, opened_ms);
    st.map_tiles = tiles;
    st.map_open_at_ms = unsafe { GetTickCount64() };
    resize_overlay();
    if !st.overlay.is_null() {
        unsafe { InvalidateRect(st.overlay, null(), 1) };
    }
    ensure_anim_timer();
}

/// Drop tiles/icons and shrink back to the normal card.
/// Safe to call when already closed.
fn close_window_map() {
    let st = state();
    if st.map_tiles.is_empty() {
        return;
    }
    crate::winmap::free_tiles(&mut st.map_tiles);
    st.map_open_at_ms = 0;
    resize_overlay();
    if !st.overlay.is_null() {
        unsafe { InvalidateRect(st.overlay, null(), 1) };
    }
}

/// Cancel paths inside the core (second finger, multi-contact,
/// slider grab) close the gesture without an effect the shell
/// can key on; sync the UI to the core after every report.
fn sync_window_map() {
    let st = state();
    if st.machine.map.is_none() && !st.map_tiles.is_empty() {
        trace_line("window-map cancelled".to_string());
        close_window_map();
    }
}

/// Arm the dwell timer for a pending center contact, disarm
/// it when the contact resolves. Contact ticks are message
/// time (32-bit tick); the timer math stays in that domain.
fn sync_dwell_timer() {
    let st = state();
    let pending = if st.machine.armed && st.cfg.window_map {
        st.machine.pending_center()
    } else {
        None
    };
    if pending == st.dwell_timer_for {
        return;
    }
    st.dwell_timer_for = pending;
    if st.overlay.is_null() {
        return;
    }
    unsafe {
        KillTimer(st.overlay, 5);
        if let Some((_, start_ms)) = pending {
            let now32 = GetTickCount64() as u32 as u64;
            let elapsed = now32.saturating_sub(start_ms);
            let remaining = st.cfg.window_map_dwell_ms.saturating_sub(elapsed);
            SetTimer(st.overlay, 5, remaining.max(10) as u32, null_mut());
        }
    }
}

/// Bring the card back after a switch hid it. No-activate,
/// same as arm: showing the card never steals focus from
/// the window the user just switched to.
fn show_overlay_if_hidden() {
    let st = state();
    if st.overlay_hidden_by_switch && !st.overlay.is_null() {
        st.overlay_hidden_by_switch = false;
        unsafe {
            ShowWindow(st.overlay, SW_SHOWNOACTIVATE);
            InvalidateRect(st.overlay, null(), 1);
        }
    }
}

fn apply(effect: Effect) {
    let st = state();
    match effect {
        Effect::None => {}
        Effect::Armed => unsafe {
            if st.cfg.now_playing {
                // Lazy spawn on first arm; hook/UI never block on
                // WinRT, the snapshot lands via WM_MEDIA_SNAPSHOT.
                if st.media.is_none() {
                    st.media = Some(crate::media::MediaWorker::spawn(st.main_hwnd as usize));
                }
                st.media_generation += 1;
                if let Some(worker) = &st.media {
                    worker.sample(st.media_generation);
                }
            }
            st.fade_step = 0;
            st.active_edge = None;
            st.overlay_hidden_by_switch = false;
            crate::winmap::free_tiles(&mut st.map_tiles);
            st.map_open_at_ms = 0;
            st.dwell_timer_for = None;
            if !st.overlay.is_null() {
                KillTimer(st.overlay, 5);
            }
            st.media_pending = None;
            st.media_revert = None;
            st.media_flash_until_ms = 0;
            // Never show or act on the previous arm's snapshot:
            // dim row until the fresh sample lands.
            st.media_snapshot = nopilot::now_playing::Snapshot::default();
            st.armed_at_ms = GetTickCount64();
            st.reduced_motion = query_reduced_motion();
            sample_stats(true);
            if !st.overlay.is_null() {
                KillTimer(st.overlay, 1);
                SetLayeredWindowAttributes(st.overlay, 0, 255, LWA_ALPHA);
            }
            GetCursorPos(&mut st.saved_cursor);
            // Freeze the cursor for real: clip it to a 1px box at
            // the saved position, and verify via GetClipCursor.
            // Re-asserted on every contact and once a second while
            // armed, in case another app resets the clip.
            ARMED.store(true, SeqCst);
            WHEEL_SWALLOWED.store(0, SeqCst);
            MOVE_SWALLOWED.store(0, SeqCst);
            let (ok, actual) = clip_to_saved();
            trace_line(format!(
                "arm cursor=({},{}) clip_ok={ok} clip=({},{})-({},{})",
                st.saved_cursor.x,
                st.saved_cursor.y,
                actual.left,
                actual.top,
                actual.right,
                actual.bottom
            ));
            st.brightness = brightness_get().unwrap_or(st.brightness);
            let probe = volume_probe(E_MULTIMEDIA);
            st.volume = probe.level.unwrap_or(st.volume);
            st.muted = probe.muted.unwrap_or(false);
            st.sent_brightness_pct = (st.brightness * 100.0).round() as i32;
            st.sent_volume_pct = (st.volume * 100.0).round() as i32;
            st.display_brightness = st.brightness;
            st.display_volume = st.volume;
            st.paint_frames = 0;
            st.paint_total_us = 0;
            st.paint_max_us = 0;
            st.coalesced_frames = 0;
            st.frame_pending = false;
            st.last_paint_ms = 0;
            if !st.overlay.is_null() {
                resize_overlay();
                ShowWindow(st.overlay, SW_SHOWNOACTIVATE);
                // Stats refresh timer exists only while armed.
                SetTimer(st.overlay, 2, 1000, null_mut());
                // Frame timer only while the arm animation runs.
                if animations_on(st) {
                    SetTimer(st.overlay, 3, 16, null_mut());
                }
                InvalidateRect(st.overlay, null(), 1);
            }
        },
        Effect::Disarmed => unsafe {
            st.overlay_hidden_by_switch = false;
            if let Some(worker) = &st.media {
                worker.release();
            }
            ARMED.store(false, SeqCst);
            trace_line(format!(
                "disarm wheel_swallowed={} move_swallowed={}",
                WHEEL_SWALLOWED.load(SeqCst),
                MOVE_SWALLOWED.load(SeqCst)
            ));
            trace_line(format!(
                "frames painted={} coalesced={} paint_avg_us={} paint_max_us={} animations={} reduced_motion={}",
                st.paint_frames,
                st.coalesced_frames,
                st.paint_total_us.checked_div(st.paint_frames).unwrap_or(0),
                st.paint_max_us,
                animations_on(st),
                st.reduced_motion
            ));
            if !st.overlay.is_null() {
                KillTimer(st.overlay, 3);
                KillTimer(st.overlay, 5);
            }
            st.dwell_timer_for = None;
            if !st.map_tiles.is_empty() {
                trace_line("window-map cancelled: disarm".to_string());
                crate::winmap::free_tiles(&mut st.map_tiles);
                st.map_open_at_ms = 0;
                resize_overlay();
            }
            st.frame_pending = false;
            st.media_pending = None;
            st.media_revert = None;
            st.media_flash_until_ms = 0;
            st.display_brightness = st.brightness;
            st.display_volume = st.volume;
            save_gesture_trace();
            st.active_edge = None;
            if !st.overlay.is_null() {
                KillTimer(st.overlay, 2);
            }
            // Hold, then fade: timer runs only during the fade, so
            // idle cost stays zero.
            if !st.overlay.is_null() {
                st.fade_step = 1;
                SetTimer(st.overlay, 1, 450, null_mut());
            }
            ClipCursor(null());
            SetCursorPos(st.saved_cursor.x, st.saved_cursor.y);
        },
        Effect::SetLevel(edge, level) => {
            show_overlay_if_hidden();
            st.active_edge = Some(edge);
            let pct = (level.clamp(0.0, 1.0) * 100.0).round() as i32;
            match edge {
                Edge::Brightness => {
                    st.brightness = level;
                    if pct != st.sent_brightness_pct {
                        match brightness_set(level) {
                            Ok(()) => st.sent_brightness_pct = pct,
                            Err(e) => {
                                // Log only. The overlay never shows a
                                // failure label; next percent retries.
                                log_brightness_failure(level, &e);
                                st.sent_brightness_pct = -1;
                            }
                        }
                    }
                }
                Edge::Volume => {
                    st.volume = level;
                    st.muted = false; // volume_set unmutes first
                    if pct != st.sent_volume_pct {
                        let hr = volume_set(level);
                        if hr < 0 {
                            // Log only, no overlay failure label.
                            // Next slide retries this percent.
                            log_volume_failure(level, hr);
                            st.sent_volume_pct = -1;
                        } else {
                            st.sent_volume_pct = pct;
                        }
                    }
                }
            }
            unsafe {
                // Freeze cursor while sliding; clicks are swallowed by hook.
                SetCursorPos(st.saved_cursor.x, st.saved_cursor.y);
            }
            request_frame();
        }
        Effect::CenterTap => {
            show_overlay_if_hidden();
            // Explicit direction from the displayed status,
            // never a toggle. No displayed session (or a status
            // that is neither playing nor paused) is a no-op
            // with a dim flash: safer than guessing a player
            // the row is not showing.
            let now = unsafe { GetTickCount64() };
            let action = if st.cfg.now_playing && st.cfg.now_playing_tap {
                st.media_snapshot.tap_action()
            } else {
                None
            };
            match action {
                Some(action) if st.media.is_some() => {
                    st.media_revert = st.media_snapshot.status;
                    st.media_pending = action.optimistic_status();
                    st.media_snapshot.status = st.media_pending;
                    st.media_flash_ok = true;
                    st.media_flash_dir = 0;
                    st.media_flash_until_ms = now + 350;
                    trace_line(format!("center-tap {}", action.name()));
                    st.media_tap_seq += 1;
                    let seq = st.media_tap_seq;
                    if let Some(worker) = &st.media {
                        worker.transport(st.media_generation, seq, action);
                    }
                }
                _ => {
                    st.media_flash_ok = false;
                    st.media_flash_until_ms = now + 350;
                    trace_line(
                        if st.media_snapshot.status.is_none() {
                            "center-tap no-op: no displayed session"
                        } else {
                            "center-tap no-op: displayed status not playing or paused"
                        }
                        .to_string(),
                    );
                }
            }
            if !st.overlay.is_null() {
                unsafe {
                    SetTimer(st.overlay, 4, 350, null_mut());
                    InvalidateRect(st.overlay, null(), 1);
                }
                ensure_anim_timer();
            }
        }
        Effect::CenterFlick(next) => {
            show_overlay_if_hidden();
            // Explicit skip on the displayed session, only
            // when it reports that direction enabled. No
            // media-key fallback, no retry. The title
            // reconciles on refresh snapshots; status does
            // not change optimistically.
            let now = unsafe { GetTickCount64() };
            let action = if st.cfg.now_playing && st.cfg.now_playing_flicks {
                st.media_snapshot.flick_action(next)
            } else {
                None
            };
            st.media_flash_dir = if next { 1 } else { -1 };
            match action {
                Some(action) if st.media.is_some() => {
                    // A skip supersedes any pending tap glyph:
                    // its failure must not revert the tap.
                    st.media_pending = None;
                    st.media_revert = None;
                    st.media_flash_ok = true;
                    st.media_flash_until_ms = now + 350;
                    trace_line(format!("center-flick {}", action.name()));
                    st.media_tap_seq += 1;
                    let seq = st.media_tap_seq;
                    if let Some(worker) = &st.media {
                        worker.transport(st.media_generation, seq, action);
                    }
                }
                _ => {
                    st.media_flash_ok = false;
                    st.media_flash_until_ms = now + 350;
                    trace_line(
                        if st.media_snapshot.status.is_none() {
                            "center-flick no-op: no displayed session"
                        } else {
                            "center-flick no-op: direction not enabled"
                        }
                        .to_string(),
                    );
                }
            }
            if !st.overlay.is_null() {
                unsafe {
                    SetTimer(st.overlay, 4, 350, null_mut());
                    InvalidateRect(st.overlay, null(), 1);
                }
                ensure_anim_timer();
            }
        }
        Effect::WindowMapOpen => {
            show_overlay_if_hidden();
            open_window_map();
        }
        Effect::WindowMapHighlight(_) => {
            // Highlight paints now, not on the coalesced
            // frame: at swipe speed a 16 ms queue reads as
            // the highlight trailing the finger.
            let st = state();
            if !st.overlay.is_null() {
                st.last_paint_ms = unsafe { GetTickCount64() };
                unsafe { InvalidateRect(st.overlay, null(), 1) };
            }
        }
        Effect::WindowMapSwitch(index) => {
            // Frozen list: switch target is the tile the
            // finger lifted on, whatever changed since open.
            let target = st.map_tiles.get(index).map(|tile| tile.hwnd);
            let tiles = st.map_tiles.len();
            close_window_map();
            // Hide the card before asking for foreground:
            // the topmost overlay must not sit over the
            // window being opened, and the switch must not
            // race the card shrinking back. Still armed,
            // cursor still clipped; only the card goes away.
            // Release-before-lift cancel already happened in
            // the core if it was going to: this is lift, the
            // commit point.
            if !st.overlay.is_null() {
                unsafe { ShowWindow(st.overlay, SW_HIDE) };
            }
            let report =
                target.map(|hwnd| crate::winmap::switch_to(hwnd, st.cfg.window_map_alt_trick));
            let ok = report.as_ref().map(|r| r.ok).unwrap_or(false);
            trace_line(match &report {
                Some(report) => {
                    format!(
                        "window-map switch idx={index} tiles={tiles} {}",
                        report.line
                    )
                }
                None => format!("window-map switch idx={index} tiles={tiles} ok=0 rung=notile"),
            });
            if ok {
                // Card stays hidden until the next gesture
                // or disarm; the switched window is the UI now.
                st.overlay_hidden_by_switch = true;
            } else {
                // Dim flash, no error text in the overlay.
                st.media_flash_ok = false;
                st.media_flash_dir = 0;
                st.media_flash_until_ms = unsafe { GetTickCount64() } + 350;
                if !st.overlay.is_null() {
                    unsafe {
                        ShowWindow(st.overlay, SW_SHOWNOACTIVATE);
                        SetTimer(st.overlay, 4, 350, null_mut());
                        InvalidateRect(st.overlay, null(), 1);
                    }
                    ensure_anim_timer();
                }
            }
        }
        Effect::WindowMapClosed => {
            trace_line("window-map closed".to_string());
            close_window_map();
        }
    }
}

unsafe extern "system" fn keyboard_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    // v0.2.4 sequence: hooks on the UI thread, state-based arm.
    // The dedicated hook thread (0.2.7) is part of the post-0.2.4
    // regression window and stays out until device evidence
    // proves it. Screenshot whitelist and arm suppression kept.
    if code >= 0 {
        let kb = &*(l as *const KBDLLHOOKSTRUCT);
        let st = state();
        if st.probe {
            println!(
                "key vk=0x{:02X} scan=0x{:02X} flags=0x{:02X} {}",
                kb.vkCode,
                kb.scanCode,
                kb.flags,
                if w == WM_KEYDOWN as usize || w == WM_SYSKEYDOWN as usize {
                    "down"
                } else {
                    "up"
                }
            );
        }
        let arm_vk = if st.cfg.arm_copilot {
            VK_F23
        } else {
            VK_CAPITAL
        };
        let key_down = w == WM_KEYDOWN as usize || w == WM_SYSKEYDOWN as usize;
        let win_down = GetAsyncKeyState(VK_LWIN) < 0 || GetAsyncKeyState(VK_RWIN) < 0;
        let shift_down = GetAsyncKeyState(VK_SHIFT) < 0;
        let screenshot = kb.vkCode == VK_SNAPSHOT || (kb.vkCode == VK_S && win_down && shift_down);
        if screenshot && key_down && st.machine.armed {
            st.arm_suppressed = true;
            let e = st.machine.disarm();
            apply(e);
            trace_line(format!(
                "screenshot-whitelist vk=0x{:02X} disarmed, cursor released",
                kb.vkCode
            ));
            return CallNextHookEx(null_mut(), code, w, l);
        }
        if kb.vkCode == arm_vk && !st.paused {
            if key_down {
                if !st.arm_suppressed {
                    let e = st.machine.arm();
                    apply(e);
                }
            } else if w == WM_KEYUP as usize || w == WM_SYSKEYUP as usize {
                st.arm_suppressed = false;
                let e = st.machine.disarm();
                apply(e);
            }
            return 1; // swallow: Copilot app never opens, Caps never toggles
        }
        if kb.vkCode == VK_ESCAPE && st.machine.armed {
            st.arm_suppressed = true;
            let e = st.machine.disarm();
            apply(e);
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && state().machine.armed {
        // Swallow everything while armed: move, clicks, wheel.
        // Counted so the gesture trace proves wheel/move events
        // were eaten instead of scrolling the page.
        match w as u32 {
            WM_MOUSEWHEEL | WM_MOUSEHWHEEL => {
                WHEEL_SWALLOWED.fetch_add(1, SeqCst);
            }
            WM_MOUSEMOVE => {
                MOVE_SWALLOWED.fetch_add(1, SeqCst);
            }
            _ => {}
        }
        return 1;
    }
    CallNextHookEx(null_mut(), code, w, l)
}

// ---------- Raw Input contact parsing ----------

fn ensure_preparsed(device: HANDLE) {
    let st = state();
    if st.device == device && !st.preparsed.is_empty() {
        return;
    }
    unsafe {
        let mut size = 0u32;
        GetRawInputDeviceInfoW(device, RIDI_PREPARSEDDATA, null_mut(), &mut size);
        if size == 0 {
            return;
        }
        let mut buf = vec![0u8; size as usize];
        if GetRawInputDeviceInfoW(
            device,
            RIDI_PREPARSEDDATA,
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
        ) == u32::MAX
        {
            return;
        }
        st.preparsed = buf;
        st.device = device;
        // Logical ranges for X (usage 0x30) and Y (0x31), Generic Desktop page.
        let mut caps = HIDP_CAPS::default();
        if HidP_GetCaps(st.preparsed.as_ptr() as *const c_void, &mut caps) < 0 {
            return;
        }
        let mut len = caps.number_input_value_caps;
        let mut vcaps = vec![HIDP_VALUE_CAPS::default(); len as usize];
        if HidP_GetValueCaps(
            0,
            vcaps.as_mut_ptr(),
            &mut len,
            st.preparsed.as_ptr() as *const c_void,
        ) < 0
        {
            return;
        }
        let mut x_links: Vec<u16> = Vec::new();
        let mut y_links: Vec<u16> = Vec::new();
        for c in &vcaps[..len as usize] {
            if c.usage_page != 0x01 {
                continue;
            }
            let (lo, hi) = if c.is_range != 0 {
                (c.union[0], c.union[1])
            } else {
                (c.union[0], c.union[0])
            };
            if lo <= 0x30 && 0x30 <= hi {
                st.x_range = (c.logical_min, c.logical_max);
                x_links.push(c.link_collection);
            }
            if lo <= 0x31 && 0x31 <= hi {
                st.y_range = (c.logical_min, c.logical_max);
                y_links.push(c.link_collection);
            }
        }
        // Finger slots = link collections carrying both X and Y.
        st.finger_links = x_links
            .into_iter()
            .filter(|l| y_links.contains(l))
            .collect();
        st.finger_links.sort_unstable();
        st.finger_links.dedup();
        if st.probe {
            println!(
                "touchpad preparsed {} bytes, X range {:?}, Y range {:?}, finger slots {:?}",
                st.preparsed.len(),
                st.x_range,
                st.y_range,
                st.finger_links
            );
        }
    }
}

fn usage_value(page: u16, usage: u16, report: &mut [u8]) -> Option<u32> {
    usage_value_link(page, 0, usage, report)
}

fn usage_value_link(page: u16, link: u16, usage: u16, report: &mut [u8]) -> Option<u32> {
    let st = state();
    if st.preparsed.is_empty() {
        return None;
    }
    unsafe {
        let mut value = 0u32;
        let status = HidP_GetUsageValue(
            0,
            page,
            link,
            usage,
            &mut value,
            st.preparsed.as_ptr() as *const c_void,
            report.as_mut_ptr(),
            report.len() as u32,
        );
        (status >= 0).then_some(value)
    }
}

/// Pressed button usages on a page/link collection. Tip switch
/// (0x42) and confidence (0x47) are BUTTON usages: reading them
/// with HidP_GetUsageValue (values only) can return
/// USAGE_NOT_FOUND per slot, which made tip always None after
/// the multi-slot parser landed. Buttons go through GetUsages.
fn pressed_buttons(page: u16, link: u16, report: &mut [u8]) -> Option<Vec<u16>> {
    let st = state();
    if st.preparsed.is_empty() {
        return None;
    }
    unsafe {
        let mut usages = [0u16; 32];
        let mut len = usages.len() as u32;
        let status = HidP_GetUsages(
            0,
            page,
            link,
            usages.as_mut_ptr(),
            &mut len,
            st.preparsed.as_ptr() as *const c_void,
            report.as_mut_ptr(),
            report.len() as u32,
        );
        (status >= 0).then(|| usages[..len as usize].to_vec())
    }
}

fn handle_raw_input(l: LPARAM) {
    let mut buf = [0u8; 1024];
    let mut size = buf.len() as u32;
    let got = unsafe {
        GetRawInputData(
            l as HANDLE,
            RID_INPUT,
            buf.as_mut_ptr() as *mut c_void,
            &mut size,
            24,
        )
    };
    if got == u32::MAX || got < 32 {
        return;
    }
    let ty = u32::from_le_bytes(buf[0..4].try_into().unwrap());
    if ty != RIM_TYPEHID {
        return;
    }
    let device = usize::from_le_bytes(buf[8..16].try_into().unwrap()) as HANDLE;
    let size_hid = u32::from_le_bytes(buf[24..28].try_into().unwrap()) as usize;
    let count = u32::from_le_bytes(buf[28..32].try_into().unwrap()) as usize;
    if size_hid == 0 || count == 0 || 32 + size_hid * count > buf.len() {
        return;
    }
    ensure_preparsed(device);
    // Message time, not processing time: if the UI thread
    // stalls, queued down/lift reports must not compress a
    // long press into a tap.
    let at_ms = unsafe { GetMessageTime() } as u32 as u64;
    // Process every report in the batch, in order. Dropping all but
    // the first loses lift/regrab transitions inside one WM_INPUT.
    for i in 0..count {
        let mut report = buf[32 + i * size_hid..32 + (i + 1) * size_hid].to_vec();
        handle_report(&mut report, size_hid, count, at_ms);
    }
}

/// One finger slot parsed from a PTP report.
struct ParsedContact {
    link: u16,
    id: u32,
    tip: Option<u32>,
    confidence: Option<u32>,
    x: Option<f32>,
    y: Option<f32>,
}

/// Append one line to the bounded gesture trace ring. Only called
/// while armed or probing, so idle cost stays zero.
fn trace_line(line: String) {
    let st = state();
    st.trace_seq += 1;
    let seq = st.trace_seq;
    if st.trace.len() >= 400 {
        st.trace.pop_front();
    }
    st.trace.push_back(format!("#{seq} {line}"));
    if st.probe {
        println!("trace {line}");
    }
}

/// The one-click gesture trace report: config, then every contact
/// the machine saw while armed (slot, contact ID, tip, position,
/// kind, delta, level). Paste it and continuity is diagnosable
/// without a probe session. Falls back to the file written on
/// disarm when this process has no trace (CLI selftest).
fn gesture_trace_report() -> String {
    let mut out = format!("NoPilot {} gesture trace\n", env!("CARGO_PKG_VERSION"));
    let in_memory: Vec<String> = unsafe {
        match (*std::ptr::addr_of!(STATE)).as_ref() {
            Some(st) if !st.trace.is_empty() => {
                out += &format!(
                    "config sensitivity={} edge_fraction={} finger_slots={:?} window_map_slide={} window_map_alt_trick={}\n",
                    st.cfg.sensitivity,
                    st.cfg.edge_fraction,
                    st.finger_links,
                    st.cfg.window_map_slide,
                    st.cfg.window_map_alt_trick
                );
                st.trace.iter().cloned().collect()
            }
            _ => Vec::new(),
        }
    };
    if !in_memory.is_empty() {
        out += &in_memory.join("\n");
        out += "\n";
        return out;
    }
    let path = appdata_file("gesture-trace.txt");
    match std::fs::read_to_string(&path) {
        Ok(text) if text.contains('#') => text,
        _ => {
            out += "no gesture trace yet: hold Copilot, slide an edge, lift, regrab, slide again, then copy the trace.\n";
            out
        }
    }
}

/// Persist the trace ring so CLI selftest can include it too.
fn save_gesture_trace() {
    let report = gesture_trace_report();
    if !report.contains('#') {
        return;
    }
    let path = appdata_file("gesture-trace.txt");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&path, report);
}

fn handle_report(report: &mut [u8], size_hid: usize, count: usize, at_ms: u64) {
    // Rollback-safe parser: the exact v0.2.4 sequence that worked
    // on Abel's Yoga (first X/Y/tip, link collection 0), plus the
    // HID contact ID so the machine can re-anchor relative on a
    // lift+regrab. The multi-slot parser (0.2.5-0.2.8) regressed
    // on real hardware; do not reintroduce it without a gesture
    // trace from the device proving slot layout.
    let st = state();
    if st.probe {
        let hex: Vec<String> = report[..size_hid.min(48)]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        println!("hid report {size_hid}B x{count}: {}", hex.join(" "));
    }
    let x_raw = usage_value(0x01, 0x30, report);
    let y_raw = usage_value(0x01, 0x31, report);
    // Tip switch is a button usage. The v0.2.4 value read works
    // at link collection 0 on the target pad; if it ever
    // returns nothing, fall back to the button read so lift
    // (and the tap that fires on it) still parses.
    let tip = usage_value(0x0D, 0x42, report).or_else(|| {
        pressed_buttons(0x0D, 0, report).map(|buttons| u32::from(buttons.contains(&0x42)))
    });
    let id = usage_value(0x0D, 0x51, report).unwrap_or(0);
    if tip == Some(0) {
        let st = state();
        let was_bound =
            st.machine.slide.map(|s| s.contact_id) == Some(id) || st.machine.slide.is_some();
        if st.probe && st.machine.slide.is_some() {
            println!("trace lift id={id} (slide cleared)");
        }
        if was_bound && (st.machine.armed || st.probe) && st.machine.slide.is_some() {
            trace_line(format!("lift id={id} slide cleared"));
        }
        // Lift resolves a pending center tap/flick. No
        // position: lift reports may carry stale or zero X/Y,
        // so resolution uses the last tip-down report.
        let cfg = st.cfg;
        let effect = st.machine.lift_contact(id, at_ms, None, &cfg);
        if st.machine.armed && usage_value(0x0D, 0x54, report) == Some(0) {
            st.machine.note_all_contacts_up();
        }
        if effect == Effect::CenterTap && (st.machine.armed || st.probe) {
            trace_line(format!("center-tap lift id={id}"));
        }
        if let Effect::CenterFlick(next) = effect {
            if st.machine.armed || st.probe {
                trace_line(format!(
                    "center-flick lift id={id} {}",
                    if next { "next" } else { "previous" }
                ));
            }
        }
        if matches!(effect, Effect::WindowMapSwitch(_) | Effect::WindowMapClosed)
            && (st.machine.armed || st.probe)
        {
            trace_line(format!("window-map lift id={id}"));
        }
        apply(effect);
        sync_window_map();
        sync_dwell_timer();
        return;
    }
    if let (Some(xr), Some(yr)) = (x_raw, y_raw) {
        let st = state();
        let contact = Contact {
            id,
            x: normalize(xr, st.x_range.0, st.x_range.1),
            y: normalize(yr, st.y_range.0, st.y_range.1),
            tip: true,
            at_ms,
        };
        if st.probe {
            println!(
                "contact id={id} raw=({xr},{yr}) norm=({:.3},{:.3}) tip={tip:?}",
                contact.x, contact.y
            );
        }
        if st.machine.armed {
            // Cursor must not move while armed: measure drift,
            // trace it, re-assert the clip on every contact.
            let mut pos = POINT::default();
            unsafe { GetCursorPos(&mut pos) };
            let drift = (pos.x - st.saved_cursor.x).abs() + (pos.y - st.saved_cursor.y).abs();
            if drift > 2 {
                trace_line(format!(
                    "cursor-drift pos=({},{}) saved=({},{}) reclipping",
                    pos.x, pos.y, st.saved_cursor.x, st.saved_cursor.y
                ));
                unsafe { SetCursorPos(st.saved_cursor.x, st.saved_cursor.y) };
            }
            // Clip re-assert at most every 250ms, not per contact:
            // ClipCursor+GetClipCursor syscalls at finger speed
            // were frame cost. Drift check above stays per contact.
            if contact.at_ms.saturating_sub(st.last_clip_ms) >= 250 {
                st.last_clip_ms = contact.at_ms;
                clip_to_saved();
            }
        }
        // Two contacts never mean media. The single-contact
        // parser cannot see a second finger, but the report's
        // contact count (Digitizer 0x54) can. Only read it in
        // tap context (tap pending, or a center contact with no
        // slide) so slider reports pay nothing extra.
        if st.machine.armed
            && (st.machine.tap.is_some()
                || st.machine.map.is_some()
                || st.machine.media_locked()
                || (st.machine.slide.is_none() && nopilot::edge_at(contact.x, &st.cfg).is_none()))
        {
            if let Some(count) = usage_value(0x0D, 0x54, report) {
                if count >= 2 {
                    let cfg = st.cfg;
                    st.machine
                        .note_multi_contact(id, contact.x, contact.at_ms, &cfg);
                    trace_line(format!("multi-contact count={count} center cancelled"));
                } else if count == 0 {
                    st.machine.note_all_contacts_up();
                }
            }
        }
        let before = st.machine.slide.map(|s| (s.edge, s.contact_id));
        let levels = (st.brightness, st.volume);
        let cfg = st.cfg;
        let effect = st.machine.contact(contact, levels, &cfg);
        if st.machine.armed || st.probe {
            let (kind, edge, level, delta) = match effect {
                Effect::SetLevel(edge, level) => {
                    let kind = match before {
                        None => "grab",
                        Some((_, prev_id)) if prev_id != id => "regrab",
                        Some((prev_edge, _)) if prev_edge != edge => "switch",
                        Some(_) => "slide",
                    };
                    let delta = st.machine.slide.map(|s| s.last_delta).unwrap_or(0.0);
                    (kind, Some(edge), Some(level), delta)
                }
                _ => ("ignore", None, None, 0.0),
            };
            // Slide trace at most every 50ms: formatting a line per
            // contact allocates at finger speed. Grab/switch/lift
            // always trace.
            let map_slide = st.machine.map.is_some();
            if (kind != "slide" && !map_slide)
                || contact.at_ms.saturating_sub(st.last_trace_slide_ms) >= 50
            {
                st.last_trace_slide_ms = contact.at_ms;
                trace_line(format!(
                    "{kind} id={id} tip={tip:?} x={:.3} y={:.3} edge={edge:?} delta={delta:+.3} level={level:?} reanchors={} map_hl={:?}",
                    contact.x,
                    contact.y,
                    st.machine.slide.map(|s| s.reanchors).unwrap_or(0),
                    st.machine.map.map(|g| g.highlight)
                ));
            }
        }
        apply(effect);
        sync_window_map();
        sync_dwell_timer();
    }
}

// ---------- overlay ----------

const WM_TIMER: u32 = 0x0113;
const WM_ERASEBKGND: u32 = 0x0014;

/// Normal flyout overlay, Opus-reviewed spec, raw GDI only: 280x84,
/// Segoe UI, rounded bars, active row emphasized. Set failures are
/// logged to %APPDATA% only; the overlay never shows a failure
/// label. No bitmaps
/// kept, fonts created per paint and freed, alpha fade on release
/// via a timer that exists only while fading.
unsafe extern "system" fn overlay_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_ERASEBKGND {
        return 1;
    }
    if m == WM_TIMER && w == 2 {
        let st = state();
        if st.machine.armed {
            clip_to_saved();
            trace_line(format!(
                "armed-check wheel_swallowed={} move_swallowed={}",
                WHEEL_SWALLOWED.load(SeqCst),
                MOVE_SWALLOWED.load(SeqCst)
            ));
            sample_stats(false);
            InvalidateRect(h, null(), 1);
        } else {
            KillTimer(h, 2);
        }
        return 0;
    }
    if m == WM_TIMER && w == 3 {
        // Frame tick: slider interpolation + bounded animations
        // + coalesced repaint. Stops when everything is static;
        // nothing repaints while idle or disarmed.
        let st = state();
        st.frame_pending = false;
        let moving = step_display_levels();
        st.last_paint_ms = GetTickCount64();
        InvalidateRect(h, null(), 1);
        if st.machine.armed && (moving || animating(st, st.last_paint_ms)) {
            st.frame_pending = true;
            SetTimer(h, 3, 16, null_mut());
        } else {
            KillTimer(h, 3);
        }
        return 0;
    }
    if m == WM_TIMER && w == 5 {
        // Dwell timer: a still center finger sends no reports,
        // so this is what opens Window map at the threshold.
        KillTimer(h, 5);
        let st = state();
        st.dwell_timer_for = None;
        let cfg = st.cfg;
        let now32 = GetTickCount64() as u32 as u64;
        let effect = st.machine.dwell_check(now32, &cfg);
        if effect == Effect::WindowMapOpen {
            trace_line("window-map dwell timer".to_string());
        } else {
            // Spent: the contact wandered or the clock is
            // off. Mark this pend handled so sync does not
            // re-arm at the minimum interval forever; the
            // contact path can still open on a later report.
            st.dwell_timer_for = st.machine.pending_center();
        }
        apply(effect);
        sync_window_map();
        sync_dwell_timer();
        return 0;
    }
    if m == WM_TIMER && w == 4 {
        // Tap flash expiry: one repaint back to normal colors,
        // then the timer stops. No idle repaint loop.
        KillTimer(h, 4);
        InvalidateRect(h, null(), 1);
        return 0;
    }
    if m == WM_TIMER {
        let st = state();
        if st.machine.armed {
            KillTimer(h, 1);
            st.fade_step = 0;
            return 0;
        }
        // Step 1 is the 450 ms hold; then 6 fade steps at 16 ms.
        st.fade_step += 1;
        if st.fade_step > 7 {
            KillTimer(h, 1);
            st.fade_step = 0;
            ShowWindow(h, SW_HIDE);
            SetLayeredWindowAttributes(h, 0, 255, LWA_ALPHA);
        } else {
            SetTimer(h, 1, 16, null_mut());
            let alpha = 255u16.saturating_sub((st.fade_step as u16 - 1) * 42) as u8;
            SetLayeredWindowAttributes(h, 0, alpha, LWA_ALPHA);
        }
        return 0;
    }
    if m == WM_PAINT {
        // Simple design:
        // two thin flat sliders, compact stats with small
        // colorful rings, WiFi line. No slabs, no hero number.
        // Shape pass is a pure-Rust coverage rasterizer
        // (nopilot::overlay) into a cached DIB; GDI draws text on
        // top. No Direct2D, no GPU state. Compact only, sized by
        // overlay_h.
        let mut ps = PAINTSTRUCT {
            hdc: null_mut(),
            fErase: 0,
            rcPaint: RECT::default(),
            fRestore: 0,
            fIncUpdate: 0,
            rgbReserved: [0; 32],
        };
        let hdc = BeginPaint(h, &mut ps);
        // No stats sampling in paint: the WLAN query can stall a
        // frame. Timer 2 samples once a second while armed.
        let mut paint_start = 0i64;
        let mut paint_freq = 0i64;
        QueryPerformanceCounter(&mut paint_start);
        QueryPerformanceFrequency(&mut paint_freq);
        let st = state();
        let dpi = {
            let d = GetDpiForWindow(h);
            if d == 0 {
                96
            } else {
                d
            }
        };
        let scale_f = dpi as f32 / 96.0;
        let scale = |v: i32| (v as f32 * scale_f).round() as i32;
        // COLORREF is 0x00BBGGRR.
        const TEXT1: u32 = 0x00F7_F5F5; // #F5F5F7
        const TEXT2: u32 = 0x009F_9898; // #98989F
        const TEXT_DIM: u32 = 0x0080_7E7E; // #7E7E80
        const AMBER: u32 = 0x000A_9FFF; // #FF9F0A
        const BLUE: u32 = 0x00FF_840A; // #0A84FF
        const GREEN: u32 = 0x0058_D130; // #30D158
        const RED_TEXT: u32 = 0x0061_69FF; // #FF6961

        let now_ms = GetTickCount64();
        let arm_progress = if animations_on(st) {
            nopilot::overlay::anim_progress(st.armed_at_ms, now_ms, 300)
        } else {
            1.0
        };
        let flash_progress = if now_ms < st.media_flash_until_ms {
            1.0 - (st.media_flash_until_ms - now_ms) as f32 / 350.0
        } else {
            1.0
        };
        let ostate = nopilot::overlay::OverlayState {
            brightness: st.display_brightness,
            volume: st.display_volume,
            active: st.active_edge,
            muted: st.muted,
            cpu_pct: st.stats.cpu_pct,
            memory_pct: st.stats.ram_pct,
            battery_pct: st.stats.battery_pct,
            charging: st.stats.plugged,
            now_playing: st.cfg.now_playing,
            arm_progress,
            media_flash: (animations_on(st) && now_ms < st.media_flash_until_ms).then_some(
                nopilot::overlay::MediaFlash {
                    ok: st.media_flash_ok,
                    progress: flash_progress,
                    dir: st.media_flash_dir,
                },
            ),
            map: (!st.map_tiles.is_empty()).then(|| {
                let gesture = st.machine.map;
                nopilot::overlay::MapView {
                    count: st.map_tiles.len(),
                    highlight: gesture.map(|g| g.highlight).unwrap_or(0),
                    current: gesture.map(|g| g.current).unwrap_or(usize::MAX),
                    progress: if animations_on(st) {
                        nopilot::overlay::anim_progress(st.map_open_at_ms, now_ms, 200)
                    } else {
                        1.0
                    },
                }
            }),
        };
        let (pw, ph, pixels) = nopilot::overlay::render(&ostate, scale_f);

        // Cached memory DC + top-down 32bpp DIB, recreated only on
        // size/DPI change. Per-paint DIB allocation was frame cost.
        if st.mem_dc.is_null() {
            st.mem_dc = CreateCompatibleDC(hdc);
        }
        if st.dib.is_null() || st.dib_w != pw || st.dib_h != ph {
            if !st.dib.is_null() {
                DeleteObject(st.dib);
                st.dib = null_mut();
                st.dib_bits = null_mut();
            }
            let mut bmi = [0u8; 40];
            bmi[0..4].copy_from_slice(&40u32.to_le_bytes());
            bmi[4..8].copy_from_slice(&(pw as i32).to_le_bytes());
            bmi[8..12].copy_from_slice(&(-(ph as i32)).to_le_bytes());
            bmi[12..14].copy_from_slice(&1u16.to_le_bytes());
            bmi[14..16].copy_from_slice(&32u16.to_le_bytes());
            let mut bits: *mut c_void = null_mut();
            st.dib = CreateDIBSection(st.mem_dc, bmi.as_ptr(), 0, &mut bits, null_mut(), 0);
            st.dib_bits = bits;
            st.dib_w = pw;
            st.dib_h = ph;
        }
        let mem = st.mem_dc;
        let dib = st.dib;
        let bits = st.dib_bits;
        if mem.is_null() || dib.is_null() || bits.is_null() {
            EndPaint(h, &ps);
            return 0;
        }
        let old_bmp = SelectObject(mem, dib);
        let dst = std::slice::from_raw_parts_mut(bits as *mut u32, pixels.len());
        for (d, s) in dst.iter_mut().zip(pixels.iter()) {
            // 0x00RRGGBB as a little-endian u32 already stores
            // B,G,R,X in DIB memory. Do not swap R and B: that
            // rendered amber blue and blue brown (v0.2.16).
            *d = nopilot::overlay::dib_pixel(*s);
        }
        SetBkMode(mem, 1); // TRANSPARENT

        let mkfont = |size: i32, weight: i32, face: &str| {
            CreateFontW(
                -scale(size),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                1,
                0,
                0,
                4, // ANTIALIASED_QUALITY: grayscale, no ClearType fringe
                0,
                wide(face).as_ptr(),
            )
        };
        // Cached fonts, recreated only on DPI change.
        if st.font_dpi != dpi {
            for font in st.font_cache.iter_mut() {
                if !font.is_null() {
                    DeleteObject(*font);
                    *font = null_mut();
                }
            }
            st.font_cache = [
                mkfont(14, 400, "Segoe UI"),
                mkfont(14, 600, "Segoe UI Semibold"),
                mkfont(13, 600, "Segoe UI Semibold"),
                mkfont(12, 400, "Segoe UI"),
                mkfont(16, 400, "Segoe MDL2 Assets"),
                mkfont(14, 400, "Segoe MDL2 Assets"),
            ];
            st.font_dpi = dpi;
        }
        let [font_name, font_strong, font_ring, font_caption, font_icon, font_small_icon] =
            st.font_cache;

        // Text helpers, positions in 96-DPI px. Rects get real
        // headroom above and below the baseline so nothing clips
        // (the old hero number clipped at the card top).
        // DT_SINGLELINE|DT_NOPREFIX|DT_END_ELLIPSIS|DT_BOTTOM.
        let draw = |text: &str,
                    left: i32,
                    right: i32,
                    baseline: i32,
                    align: u32,
                    font: *mut c_void,
                    color: u32| {
            SelectObject(mem, font);
            SetTextColor(mem, color);
            let mut rect = RECT {
                left: scale(left),
                top: scale(baseline - 28),
                right: scale(right),
                bottom: scale(baseline + 5),
            };
            let t = wide(text);
            DrawTextW(
                mem,
                t.as_ptr(),
                t.len() as i32 - 1,
                &mut rect,
                0x20 | align | 0x800 | 0x8000 | 0x8,
            );
        };
        let draw_center =
            |text: &str, cx: i32, baseline: i32, half_w: i32, font: *mut c_void, color: u32| {
                draw(text, cx - half_w, cx + half_w, baseline, 0x1, font, color)
            };

        let bri_pct = (st.brightness * 100.0).round() as i32;
        let vol_pct = (st.volume * 100.0).round() as i32;
        // Slider rows: icon + name left, percent right, bar under
        // (shape pass). Sliding dims the other row, layout fixed.
        let rows = [
            (
                "\u{E706}",
                "Brightness",
                format!("{bri_pct}%"),
                30,
                Edge::Brightness,
                AMBER,
            ),
            (
                if st.muted {
                    "\u{E74F}"
                } else {
                    match vol_pct {
                        0 => "\u{E992}",
                        1..=33 => "\u{E993}",
                        34..=66 => "\u{E994}",
                        _ => "\u{E995}",
                    }
                },
                "Volume",
                if st.muted {
                    "Muted".to_string()
                } else {
                    format!("{vol_pct}%")
                },
                74,
                Edge::Volume,
                BLUE,
            ),
        ];
        for (glyph, name, value, baseline, edge, accent) in rows {
            let dim = st.active_edge.is_some() && st.active_edge != Some(edge);
            let active = st.active_edge == Some(edge);
            let name_color = if dim { TEXT_DIM } else { TEXT1 };
            let icon_color = if dim {
                TEXT_DIM
            } else if edge == Edge::Volume && st.muted {
                TEXT2
            } else {
                accent
            };
            draw_center(glyph, 28, baseline, 12, font_icon, icon_color);
            draw(
                name,
                44,
                220,
                baseline,
                0x0,
                if active { font_strong } else { font_name },
                name_color,
            );
            draw(
                &value,
                200,
                280,
                baseline,
                0x2,
                font_strong,
                if dim || (edge == Edge::Volume && st.muted) {
                    TEXT_DIM
                } else {
                    TEXT1
                },
            );
        }

        // Everything below the now-playing row shifts down by
        // its height; slider rows above never move.
        let dy = if st.cfg.now_playing {
            nopilot::overlay::NOW_PLAYING_H as i32
        } else {
            0
        };

        // Now-playing row: glyph, title line, detail line under
        // it, or one dim line when nothing plays. Center tap
        // flips the glyph optimistically and flashes it green;
        // a no-op or failed tap flashes dim instead. No failure
        // label.
        if st.cfg.now_playing {
            let snap = &st.media_snapshot;
            let title_y = nopilot::overlay::NOW_PLAYING_BASELINE;
            let detail_y = nopilot::overlay::NOW_PLAYING_DETAIL_BASELINE;
            let mid_y = nopilot::overlay::NOW_PLAYING_MID_BASELINE;
            let flash = now_ms < st.media_flash_until_ms;
            // Row fades and slides in on arm (6 px, ease-out);
            // static once arm_progress reaches 1.
            let row_ease = nopilot::overlay::ease_out_cubic(arm_progress);
            let row_dx = ((1.0 - row_ease) * 6.0).round() as i32;
            let row_title = lerp_colorref(0x004C_4A4A, TEXT1, row_ease);
            let row_detail = lerp_colorref(0x003A_3838, TEXT2, row_ease);
            let row_dim = lerp_colorref(0x003A_3838, TEXT_DIM, row_ease);
            if let Some(lines) = snap.row_lines() {
                // MDL2: E768 play triangle shown while paused,
                // E769 pause bars while playing.
                let glyph = if snap.is_playing() {
                    "\u{E769}"
                } else {
                    "\u{E768}"
                };
                // Glyph pop on tap: green fading back to normal
                // while rising 2 px into place. Dim flash stays
                // dim. Animations off: static flash color only.
                let glyph_color = if flash && st.media_flash_ok {
                    if animations_on(st) {
                        lerp_colorref(GREEN, TEXT1, flash_progress)
                    } else {
                        GREEN
                    }
                } else if flash {
                    TEXT_DIM
                } else {
                    row_title
                };
                let glyph_dy = if flash && st.media_flash_ok && animations_on(st) {
                    -((1.0 - flash_progress) * 2.0).round() as i32
                } else {
                    0
                };
                // Flick: glyph slides toward the skip
                // direction and settles back.
                let glyph_dx = if flash && st.media_flash_ok && animations_on(st) {
                    (st.media_flash_dir as f32 * (1.0 - flash_progress) * 6.0).round() as i32
                } else {
                    0
                };
                draw_center(
                    glyph,
                    28 + row_dx + glyph_dx,
                    mid_y + glyph_dy,
                    12,
                    font_icon,
                    glyph_color,
                );
                let failed = flash && !st.media_flash_ok;
                draw(
                    lines.title,
                    44 + row_dx,
                    280,
                    if lines.detail.is_empty() && lines.source.is_none() {
                        mid_y
                    } else {
                        title_y
                    },
                    0x0,
                    font_name,
                    if failed { TEXT_DIM } else { row_title },
                );
                // Source label only when more than one session
                // exists, so a browser hijack explains itself.
                // It holds still while the row slides in.
                let detail_right = if let Some(source) = lines.source {
                    draw(
                        source,
                        208,
                        280,
                        detail_y,
                        0x2,
                        font_caption,
                        if failed { TEXT_DIM } else { row_detail },
                    );
                    198
                } else {
                    280
                };
                if !lines.detail.is_empty() {
                    draw(
                        lines.detail,
                        44 + row_dx,
                        detail_right,
                        detail_y,
                        0x0,
                        font_caption,
                        if failed { TEXT_DIM } else { row_detail },
                    );
                }
            } else {
                let dim = if flash && !st.media_flash_ok {
                    0x004C_4A4A // darker than TEXT_DIM: the dim flash
                } else {
                    row_dim
                };
                draw_center("\u{E8D6}", 28 + row_dx, mid_y, 12, font_icon, dim);
                draw(
                    "Nothing playing",
                    44 + row_dx,
                    280,
                    mid_y,
                    0x0,
                    font_name,
                    dim,
                );
            }
        }

        // Window map: full title of the highlighted window on
        // its own line, then icon + short title per tile. Rings
        // and bottom row hide while the map is open so the card
        // stays compact; sliders/row never move.
        if !st.map_tiles.is_empty() {
            let highlight = st.machine.map.map(|g| g.highlight).unwrap_or(0);
            if let Some(tile) = st.map_tiles.get(highlight) {
                draw(
                    &tile.title,
                    20,
                    280,
                    nopilot::overlay::MAP_TITLE_BASELINE + dy,
                    0x0,
                    font_name,
                    TEXT1,
                );
            }
            for (i, tile) in st.map_tiles.iter().enumerate() {
                let (tx, ty, tw, _th) = nopilot::overlay::tile_rect(i, st.cfg.now_playing);
                let (tx, ty, tw) = (tx as i32, ty as i32, tw as i32);
                let cx = tx + tw / 2;
                // Borrowed icons can die with their owner
                // while the map is open; a failed draw falls
                // back to the initial letter, never blank.
                let drew_icon = !tile.icon.is_null()
                    && DrawIconEx(
                        mem,
                        scale(cx - 10),
                        scale(ty + 5),
                        tile.icon,
                        scale(20),
                        scale(20),
                        0,
                        null_mut(),
                        3, // DI_NORMAL
                    ) != 0;
                if !drew_icon {
                    // No icon: app/title initial, never blank.
                    let initial = tile
                        .app
                        .chars()
                        .next()
                        .or_else(|| tile.title.chars().next())
                        .map(|c| c.to_uppercase().collect::<String>())
                        .unwrap_or_default();
                    draw_center(&initial, cx, ty + 18, 14, font_strong, TEXT2);
                }
                let title_color = if i == highlight {
                    TEXT1
                } else if tile.minimized {
                    TEXT_DIM
                } else {
                    TEXT2
                };
                draw_center(&tile.title, cx, ty + 35, 28, font_caption, title_color);
            }
        }

        if st.map_tiles.is_empty() {
            // Ring values + captions. Centers shared with rasterizer.
            let centers = nopilot::overlay::ring_centers(st.stats.battery_pct.is_some());
            let cpu_text = nopilot::overlay::ring_value_text(st.stats.cpu_pct);
            let mut ring_labels: Vec<(String, String, u32)> = vec![
                (cpu_text, "CPU".into(), TEXT1),
                (
                    nopilot::overlay::ring_value_text(Some(st.stats.ram_pct)),
                    "Memory".into(),
                    TEXT1,
                ),
            ];
            if let Some(batt) = st.stats.battery_pct {
                let low = batt <= 20 && !st.stats.plugged;
                ring_labels.push((
                    nopilot::overlay::ring_value_text(Some(batt as u32)),
                    if st.stats.charging {
                        "Charging".into()
                    } else if st.stats.plugged {
                        "Plugged".into()
                    } else {
                        "Battery".into()
                    },
                    if low { RED_TEXT } else { TEXT1 },
                ));
            }
            for (i, (value, caption, vcolor)) in ring_labels.iter().enumerate() {
                let cx = centers[i] as i32;
                draw_center(value, cx, 138 + dy, 26, font_ring, *vcolor);
                // Plugged in: green bolt left of the caption, group
                // centered on the ring. Caption text stays neutral.
                if i == 2 && st.stats.plugged {
                    SelectObject(mem, font_caption);
                    let mut extent = POINT::default();
                    let ct = wide(caption);
                    GetTextExtentPoint32W(mem, ct.as_ptr(), ct.len() as i32 - 1, &mut extent);
                    let text_w = (extent.x as f32 / scale_f) as i32;
                    let gx = cx - (12 + 2 + text_w) / 2;
                    draw_center("\u{E945}", gx + 6, 173 + dy, 8, font_small_icon, GREEN);
                    draw(
                        caption,
                        gx + 14,
                        gx + 14 + 80,
                        173 + dy,
                        0x0,
                        font_caption,
                        TEXT2,
                    );
                } else {
                    draw_center(caption, cx, 173 + dy, 40, font_caption, TEXT2);
                }
            }

            // Bottom row, same format three times: icon + label in
            // columns under the rings (WiFi, Bluetooth, uptime).
            // Labels ellipsize inside their column.
            let wifi_glyph = if st.stats.wifi_ssid.is_empty() {
                "\u{E701}"
            } else {
                match st.stats.wifi_signal.unwrap_or(0) {
                    0..=25 => "\u{E872}",
                    26..=50 => "\u{E873}",
                    51..=75 => "\u{E874}",
                    _ => "\u{E701}",
                }
            };
            let wifi_text = if st.stats.wifi_ssid.is_empty() {
                "No Wi-Fi".to_string()
            } else {
                st.stats.wifi_ssid.clone()
            };
            let bt_text = if st.stats.bluetooth.is_empty() {
                "Bluetooth".to_string()
            } else {
                st.stats.bluetooth.clone()
            };
            let bottom = [
                (wifi_glyph, wifi_text),
                ("\u{E702}", bt_text),
                (
                    "\u{E823}",
                    nopilot::overlay::format_uptime(st.stats.uptime_ms),
                ),
            ];
            for (i, (glyph, text)) in bottom.iter().enumerate() {
                let cx = [63, 150, 237][i];
                SelectObject(mem, font_caption);
                let mut extent = POINT::default();
                let wt = wide(text);
                GetTextExtentPoint32W(mem, wt.as_ptr(), wt.len() as i32 - 1, &mut extent);
                let text_w = ((extent.x as f32 / scale_f) as i32).min(64);
                let gx = cx - (14 + 4 + text_w) / 2;
                draw_center(glyph, gx + 7, 193 + dy, 10, font_small_icon, TEXT2);
                draw(
                    text,
                    gx + 18,
                    gx + 18 + 64,
                    193 + dy,
                    0x0,
                    font_caption,
                    TEXT2,
                );
            }
        }

        BitBlt(hdc, 0, 0, pw as i32, ph as i32, mem, 0, 0, 0x00CC_0020); // SRCCOPY
        SelectObject(mem, old_bmp);
        let mut paint_end = 0i64;
        QueryPerformanceCounter(&mut paint_end);
        if paint_freq > 0 {
            let us = ((paint_end - paint_start).max(0) as u64 * 1_000_000) / paint_freq as u64;
            st.paint_frames += 1;
            st.paint_total_us += us;
            st.paint_max_us = st.paint_max_us.max(us);
        }
        EndPaint(h, &ps);
        return 0;
    }
    DefWindowProcW(h, m, w, l)
}

// ---------- tray + autostart ----------

/// Wrench/screwdriver icon. First choice is the exe resource
/// (resource 1, embedded by build.rs). If that is missing (a build
/// with no resource compiler shipped exactly that bug: generic tray
/// icon after update), fall back to the ICO bytes compiled into the
/// binary and create the icon from the 32px PNG entry directly.
/// Stock icon only if both fail.
fn app_icon() -> *mut c_void {
    unsafe {
        let icon = LoadIconW(GetModuleHandleW(null()), 1);
        if !icon.is_null() {
            return icon;
        }
        static ICO: &[u8] = include_bytes!("../assets/nopilot.ico");
        if ICO.len() > 6 {
            let count = u16::from_le_bytes([ICO[4], ICO[5]]) as usize;
            let mut best: Option<(u32, usize, usize)> = None; // width, offset, size
            for i in 0..count {
                let e = 6 + i * 16;
                if e + 16 > ICO.len() {
                    break;
                }
                let width = if ICO[e] == 0 { 256 } else { ICO[e] as u32 };
                let size =
                    u32::from_le_bytes([ICO[e + 8], ICO[e + 9], ICO[e + 10], ICO[e + 11]]) as usize;
                let offset =
                    u32::from_le_bytes([ICO[e + 12], ICO[e + 13], ICO[e + 14], ICO[e + 15]])
                        as usize;
                if offset + size > ICO.len() {
                    continue;
                }
                // Prefer 32px (tray at 200% DPI), else nearest above 16.
                let score = (width as i32 - 32).abs();
                if best
                    .map(|(w, _, _)| (w as i32 - 32).abs() > score)
                    .unwrap_or(true)
                {
                    best = Some((width, offset, size));
                }
            }
            if let Some((width, offset, size)) = best {
                let icon = CreateIconFromResourceEx(
                    ICO[offset..].as_ptr(),
                    size as u32,
                    1, // fIcon
                    0x0003_0000,
                    width as i32,
                    width as i32,
                    0,
                );
                if !icon.is_null() {
                    return icon;
                }
            }
        }
        LoadIconW(null_mut(), IDI_APPLICATION)
    }
}

fn tray(hwnd: HWND, add: bool) {
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = 1;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = app_icon();
        for (i, c) in "NoPilot: hold Copilot, slide edges"
            .encode_utf16()
            .enumerate()
        {
            data.szTip[i] = c;
        }
        if add {
            // Delete first so a stale cached generic icon from an
            // older build at the same path cannot stick around.
            // Retry: at login Explorer's tray may not exist yet,
            // and a single failed NIM_ADD left no icon (and no
            // way to reach the menu) after restart.
            Shell_NotifyIconW(NIM_DELETE, &mut data);
            for attempt in 0..10 {
                if Shell_NotifyIconW(NIM_ADD, &mut data) != 0 {
                    break;
                }
                startup_log(&format!("tray NIM_ADD attempt {attempt} failed"));
                Sleep(500);
            }
        } else {
            Shell_NotifyIconW(NIM_DELETE, &mut data);
        }
    }
}

const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const HKEY_CURRENT_USER: usize = 0x8000_0001;

fn autostart(enabled: Option<bool>) -> bool {
    unsafe {
        let mut key: *mut c_void = null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER as *mut c_void,
            wide(RUN_KEY).as_ptr(),
            0,
            0xF003F,
            &mut key,
        ) != 0
        {
            return false;
        }
        let name = wide("NoPilot");
        let result = match enabled {
            None => {
                let mut len = 0u32;
                RegQueryValueExW(
                    key,
                    name.as_ptr(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    &mut len,
                ) == 0
            }
            Some(true) => {
                // Point at the installed exe, not wherever this
                // copy happens to run from (Downloads extract):
                // a Run value into a deleted folder is why
                // NoPilot did not come back after restart.
                let installed = install_dir().join("nopilot.exe");
                let path = if installed.exists() {
                    installed.display().to_string()
                } else {
                    std::env::current_exe()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
                };
                let value = wide(&format!("\"{path}\""));
                RegSetValueExW(
                    key,
                    name.as_ptr(),
                    0,
                    1,
                    value.as_ptr() as *const u8,
                    (value.len() * 2) as u32,
                ) == 0
            }
            Some(false) => RegDeleteValueW(key, name.as_ptr()) == 0,
        };
        RegCloseKey(key);
        result
    }
}

/// Append one line to %APPDATA%\nopilot\startup.log so a failed
/// login start is diagnosable after the fact.
fn startup_log(line: &str) {
    let path = appdata_file("startup.log");
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    use std::io::Write;
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
    {
        let _ = writeln!(f, "{line}");
    }
}

/// If autostart is enabled, make sure the Run value points at an
/// exe that exists: the installed copy if present, else this exe.
/// Self-heals a stale Downloads path on every tray start.
fn heal_autostart() {
    if !autostart(None) {
        return;
    }
    let installed = install_dir().join("nopilot.exe");
    let target = if installed.exists() {
        installed
    } else if let Ok(current) = std::env::current_exe() {
        current
    } else {
        return;
    };
    if set_autostart_path(&target) {
        startup_log(&format!("autostart healed to {}", target.display()));
    }
}

fn tray_menu(hwnd: HWND) {
    unsafe {
        let menu = CreatePopupMenu();
        let st = state();
        AppendMenuW(
            menu,
            MF_STRING,
            1,
            wide(if st.paused { "Resume" } else { "Pause" }).as_ptr(),
        );
        AppendMenuW(
            menu,
            MF_STRING,
            2,
            wide(if autostart(None) {
                "Disable autostart"
            } else {
                "Enable autostart"
            })
            .as_ptr(),
        );
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, 6, wide("Copy self-test report").as_ptr());
        AppendMenuW(menu, MF_STRING, 7, wide("Copy gesture trace").as_ptr());
        AppendMenuW(menu, MF_STRING, 4, wide("Check for updates").as_ptr());
        if crate::update::has_backup() {
            AppendMenuW(menu, MF_STRING, 5, wide("Rollback to previous").as_ptr());
        }
        AppendMenuW(menu, MF_SEPARATOR, 0, null());
        AppendMenuW(menu, MF_STRING, 3, wide("Exit NoPilot").as_ptr());
        let mut pt = POINT::default();
        GetCursorPos(&mut pt);
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            pt.x,
            pt.y,
            0,
            hwnd,
            null(),
        );
        DestroyMenu(menu);
        match cmd {
            1 => {
                let st = state();
                st.paused = !st.paused;
                PAUSED.store(st.paused, SeqCst);
                if st.paused {
                    ARMED.store(false, SeqCst);
                    ClipCursor(null());
                    let e = st.machine.disarm();
                    apply(e);
                }
            }
            2 => {
                let now = autostart(None);
                autostart(Some(!now));
            }
            3 => {
                tray(hwnd, false);
                PostQuitMessage(0);
            }
            6 => {
                let ok = selftest() == 0;
                MessageBoxW(
                    hwnd,
                    wide(if ok {
                        "Self-test OK. Report copied to clipboard."
                    } else {
                        "Self-test FAILED. Report copied to clipboard, paste it."
                    })
                    .as_ptr(),
                    wide("NoPilot").as_ptr(),
                    0,
                );
            }
            7 => {
                save_gesture_trace();
                let report = gesture_trace_report();
                let copied = copy_to_clipboard(&report);
                MessageBoxW(
                    hwnd,
                    wide(if copied {
                        "Gesture trace copied to clipboard. Paste it."
                    } else {
                        "Gesture trace saved to %APPDATA%\\nopilot\\gesture-trace.txt"
                    })
                    .as_ptr(),
                    wide("NoPilot").as_ptr(),
                    0,
                );
            }
            4 => crate::update::tray_check(hwnd as usize),
            5 => crate::update::tray_rollback(hwnd as usize),
            _ => {}
        }
    }
}

unsafe extern "system" fn main_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Explorer restarted (or finished starting after login):
    // re-add the tray icon or it is gone until next launch.
    static TASKBAR_CREATED: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let mut tc = TASKBAR_CREATED.load(SeqCst);
    if tc == 0 {
        tc = RegisterWindowMessageW(wide("TaskbarCreated").as_ptr());
        TASKBAR_CREATED.store(tc, SeqCst);
    }
    if m == tc && tc != 0 {
        tray(h, true);
        return 0;
    }
    match m {
        WM_INPUT => {
            handle_raw_input(l);
            0
        }
        WM_ARM => {
            let e = state().machine.arm();
            apply(e);
            0
        }
        WM_DISARM => {
            let e = state().machine.disarm();
            apply(e);
            0
        }
        WM_MEDIA_SNAPSHOT => {
            let st = state();
            if let Some(worker) = &st.media {
                while let Ok(reply) = worker.replies.try_recv() {
                    if reply.generation != st.media_generation {
                        continue;
                    }
                    if reply.command_failed && reply.seq == st.media_tap_seq {
                        // Revert the optimistic glyph, flash dim.
                        // Static error strings only in the trace.
                        if let Some(revert) = st.media_revert.take() {
                            st.media_snapshot.status = Some(revert);
                        }
                        st.media_pending = None;
                        st.media_flash_ok = false;
                        st.media_flash_until_ms = GetTickCount64() + 350;
                        if !st.overlay.is_null() {
                            SetTimer(st.overlay, 4, 350, null_mut());
                        }
                        ensure_anim_timer();
                        trace_line(format!(
                            "media command failed: {}",
                            reply.error.unwrap_or("unknown")
                        ));
                    }
                    // Refresh from an earlier tap must not revert
                    // a newer tap's optimistic glyph.
                    if reply.seq != 0 && reply.seq < st.media_tap_seq {
                        continue;
                    }
                    if let Some(snapshot) = reply.snapshot {
                        if let Some(err) = &reply.error {
                            trace_line(format!("now-playing sample error: {err}"));
                        }
                        let incoming_status = snapshot.status;
                        let pending = st.media_pending;
                        st.media_snapshot
                            .reconcile(snapshot, pending, reply.final_refresh);
                        if reply.final_refresh
                            || incoming_status.is_none()
                            || incoming_status == pending
                        {
                            st.media_pending = None;
                            st.media_revert = None;
                        }
                    }
                }
            }
            if st.machine.armed && !st.overlay.is_null() {
                InvalidateRect(st.overlay, null(), 1);
            }
            0
        }
        WM_RESTART_QUIT => {
            // Updater launched the new version; leave the tray cleanly.
            tray(h, false);
            PostQuitMessage(0);
            0
        }
        WM_TRAY => {
            if l as u32 == WM_RBUTTONUP || l as u32 == WM_LBUTTONUP {
                tray_menu(h);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(h, m, w, l),
    }
}

fn config_path() -> std::path::PathBuf {
    let base = std::env::var("APPDATA").unwrap_or_else(|_| ".".into());
    std::path::PathBuf::from(base)
        .join("nopilot")
        .join("config.txt")
}

fn load_config() -> Config {
    let path = config_path();
    match std::fs::read_to_string(&path) {
        Ok(text) => Config::parse(&text),
        Err(_) => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(
                &path,
                "# NoPilot config\n# arm_key = copilot | caps\narm_key = copilot\nedge_fraction = 0.12\nsensitivity = 1.0\n# now_playing = on | off (row in the overlay)\nnow_playing = on\n# now_playing_tap = on | off (center tap play/pause)\nnow_playing_tap = on\n# tap_movement = 0.03 (max tap travel, fraction of pad width)\ntap_movement = 0.03\n# now_playing_flicks = on | off (center flick next/previous)\nnow_playing_flicks = on\n# flick_distance = 0.10 (min flick travel, fraction of pad width)\nflick_distance = 0.10\n# animations = on | off (overlay motion; Windows reduced-motion wins)\nanimations = on\n# window_map = on | off (center dwell opens recent windows, slide, lift to switch)\nwindow_map = on\n# window_map_dwell_ms = 300 (still center press that opens the map)\nwindow_map_dwell_ms = 300\n# window_map_tiles = 8 (recent windows shown, 2-8)\nwindow_map_tiles = 8\n# window_map_slide = 0.075 (slide travel per tile, fraction of pad width; smaller is faster)\nwindow_map_slide = 0.075\n# window_map_alt_trick = off (last-resort Alt tap if switching is refused; synthetic key, leave off unless needed)\nwindow_map_alt_trick = off\n",
            );
            Config::default()
        }
    }
}

pub fn run(probe: bool) -> i32 {
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(wide(APP_USER_MODEL_ID).as_ptr());
        CoInitializeEx(null_mut(), 2); // COINIT_APARTMENTTHREADED
        if !probe {
            // GUI subsystem: no console exists to hide. The mutex also
            // covers restart-after-update, where the old process is
            // still exiting; wait briefly for it to release.
            let mut waited = 0;
            loop {
                CreateMutexW(null_mut(), 0, wide("NoPilotSingleInstance").as_ptr());
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    break;
                }
                if waited >= 50 {
                    return 1; // already running in the tray
                }
                Sleep(100);
                waited += 1;
            }
        }
        let inst = GetModuleHandleW(null());
        let cfg = load_config();
        *addr_of_mut!(STATE) = Some(State {
            cfg,
            machine: Machine::default(),
            paused: false,
            probe,
            main_hwnd: null_mut(),
            overlay: null_mut(),
            saved_cursor: POINT::default(),
            brightness: brightness_get().unwrap_or(0.5),
            volume: volume_get().unwrap_or(0.5),
            sent_brightness_pct: -1,
            sent_volume_pct: -1,
            active_edge: None,
            muted: false,
            display_brightness: 0.5,
            display_volume: 0.5,
            last_paint_ms: 0,
            frame_pending: false,
            paint_frames: 0,
            paint_total_us: 0,
            paint_max_us: 0,
            coalesced_frames: 0,
            last_clip_ms: 0,
            last_trace_slide_ms: 0,
            font_cache: [null_mut(); 6],
            font_dpi: 0,
            mem_dc: null_mut(),
            dib: null_mut(),
            dib_bits: null_mut(),
            dib_w: 0,
            dib_h: 0,
            stats: Stats::default(),
            stats_at_ms: 0,
            bt_at_ms: 0,
            cpu_prev: None,
            fade_step: 0,
            wmi_services: null_mut(),
            wmi_method_class: null_mut(),
            wmi_path: String::new(),
            preparsed: Vec::new(),
            finger_links: Vec::new(),
            trace: std::collections::VecDeque::new(),
            trace_seq: 0,
            arm_suppressed: false,
            media: None,
            media_snapshot: nopilot::now_playing::Snapshot::default(),
            media_generation: 0,
            media_pending: None,
            media_revert: None,
            media_tap_seq: 0,
            media_flash_until_ms: 0,
            media_flash_ok: false,
            media_flash_dir: 0,
            armed_at_ms: 0,
            reduced_motion: false,
            map_tiles: Vec::new(),
            map_open_at_ms: 0,
            overlay_hidden_by_switch: false,
            dwell_timer_for: None,
            device: null_mut(),
            x_range: (0, 1000),
            y_range: (0, 1000),
            kb_hook: null_mut(),
            mouse_hook: null_mut(),
        });

        let main_class = wide("NoPilotMain");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(main_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: app_icon(),
            hCursor: LoadCursorW(null_mut(), IDC_ARROW),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: main_class.as_ptr(),
        };
        RegisterClassW(&wc);
        let hwnd = CreateWindowExW(
            0,
            main_class.as_ptr(),
            wide("NoPilot").as_ptr(),
            0,
            0,
            0,
            0,
            0,
            HWND_MESSAGE as HWND,
            null_mut(),
            inst,
            null_mut(),
        );
        state().main_hwnd = hwnd;

        // Overlay: created once, hidden until armed, click-through.
        let overlay_class = wide("NoPilotOverlay");
        let wc = WNDCLASSW {
            style: 0,
            lpfnWndProc: Some(overlay_proc),
            cbClsExtra: 0,
            cbWndExtra: 0,
            hInstance: inst,
            hIcon: null_mut(),
            hCursor: null_mut(),
            hbrBackground: null_mut(),
            lpszMenuName: null(),
            lpszClassName: overlay_class.as_ptr(),
        };
        RegisterClassW(&wc);
        let screen_w = GetSystemMetrics(0);
        let overlay = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE,
            overlay_class.as_ptr(),
            wide("NoPilot").as_ptr(),
            WS_POPUP,
            (screen_w - 300) / 2,
            16,
            300,
            nopilot::overlay::OVERLAY_H as i32,
            null_mut(),
            null_mut(),
            inst,
            null_mut(),
        );
        SetLayeredWindowAttributes(overlay, 0, 255, LWA_ALPHA);
        // DWMWA_WINDOW_CORNER_PREFERENCE=33 (2=round), BORDER_COLOR=34.
        let corner: u32 = 2;
        DwmSetWindowAttribute(overlay, 33, &corner as *const u32 as *const c_void, 4);
        let border: u32 = 0x003A_3838; // #38383A in BGR
        DwmSetWindowAttribute(overlay, 34, &border as *const u32 as *const c_void, 4);
        state().overlay = overlay;

        // Precision TouchPad: Digitizer usage page 0x0D, touchpad usage 0x05.
        let device = RAWINPUTDEVICE {
            usUsagePage: 0x0D,
            usUsage: 0x05,
            dwFlags: RIDEV_INPUTSINK,
            hwndTarget: hwnd,
        };
        if RegisterRawInputDevices(&device, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32) == 0 {
            eprintln!("RegisterRawInputDevices failed: {}", GetLastError());
            return 1;
        }

        // v0.2.4 hook install, with one delayed retry: at login
        // the desktop may not be ready the instant the Run key
        // fires, and a failed hook install used to exit silently.
        for attempt in 0..5 {
            state().kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, keyboard_hook, inst, 0);
            state().mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, mouse_hook, inst, 0);
            if !state().kb_hook.is_null() && !state().mouse_hook.is_null() {
                break;
            }
            startup_log(&format!(
                "hook install attempt {attempt} failed: {}",
                GetLastError()
            ));
            Sleep(500);
        }
        if state().kb_hook.is_null() || state().mouse_hook.is_null() {
            eprintln!("hook install failed: {}", GetLastError());
            return 1;
        }
        if !probe {
            heal_autostart();
            heal_start_menu_shortcut();
        }

        if probe {
            probe_diagnostics();
            println!("NoPilot probe. Slide a finger on the touchpad edges.");
            println!("Press the Copilot key and Caps Lock, watch vk codes.");
            println!("Ctrl+C to stop. Paste this output back for calibration.");
        } else {
            tray(hwnd, true);
        }

        let mut msg: MSG = std::mem::zeroed();
        while GetMessageW(&mut msg, null_mut(), 0, 0) > 0 {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
        UnhookWindowsHookEx(state().kb_hook);
        UnhookWindowsHookEx(state().mouse_hook);
        DestroyWindow(overlay);
        DestroyWindow(hwnd);
        0
    }
}

// ---------- console attach, detached launch, install ----------

/// CLI subcommands under the GUI subsystem: borrow the parent terminal
/// (PowerShell/cmd) so output is visible. Falls back to a fresh console
/// when double-clicked with arguments via a shortcut.
pub fn attach_console() {
    unsafe {
        if AttachConsole(u32::MAX) == 0 {
            // ATTACH_PARENT_PROCESS failed: no parent console.
            AllocConsole();
        }
        // Point std handles at the console we just attached to; the
        // GUI-subsystem process started with invalid ones.
        for (which, name) in [(-11i32, "CONOUT$"), (-12i32, "CONOUT$"), (-10i32, "CONIN$")] {
            let access = if which == -10 {
                GENERIC_READ
            } else {
                GENERIC_WRITE
            };
            let h = CreateFileW(
                wide(name).as_ptr(),
                access,
                0x1 | 0x2,
                null_mut(),
                3,
                0,
                null_mut(),
            );
            if h as isize != -1 {
                SetStdHandle(which, h);
            }
        }
    }
}

/// Launch an exe fully detached: no console, survives this process.
pub fn launch_detached(path: &std::path::Path) -> bool {
    unsafe {
        let mut startup: STARTUPINFOW = std::mem::zeroed();
        startup.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        let mut info: PROCESS_INFORMATION = std::mem::zeroed();
        let mut cmd = wide(&format!("\"{}\"", path.display()));
        // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP
        let ok = CreateProcessW(
            null(),
            cmd.as_mut_ptr(),
            null_mut(),
            null_mut(),
            0,
            0x0000_0008 | 0x0000_0200,
            null_mut(),
            null(),
            &mut startup,
            &mut info,
        );
        if ok != 0 {
            CloseHandle(info.process);
            CloseHandle(info.thread);
        }
        ok != 0
    }
}

pub fn install_dir() -> std::path::PathBuf {
    let base = std::env::var("LOCALAPPDATA").unwrap_or_else(|_| ".".into());
    std::path::PathBuf::from(base).join("NoPilot")
}

/// The Start Menu Programs shortcut is what Windows Search indexes
/// as an installed app. It must live under Programs (not just the
/// Desktop) or searching "NoPilot" finds the Downloads zip instead.
fn start_menu_shortcut() -> Option<std::path::PathBuf> {
    std::env::var("APPDATA").ok().map(|appdata| {
        std::path::PathBuf::from(appdata).join(r"Microsoft\Windows\Start Menu\Programs\NoPilot.lnk")
    })
}

fn shortcut_paths() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    if let Some(start) = start_menu_shortcut() {
        paths.push(start);
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        paths.push(std::path::PathBuf::from(profile).join(r"Desktop\NoPilot.lnk"));
    }
    paths
}

// Shell shortcut GUIDs, exact bytes, asserted in tests like the
// Core Audio GUIDs: one wrong byte is a silent E_NOINTERFACE.
// IID_IPropertyStore {886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99}
const IID_IPROPERTY_STORE: [u8; 16] = [
    0xEB, 0x8E, 0x6D, 0x88, 0xF2, 0x8C, 0x46, 0x44, 0x8D, 0x02, 0xCD, 0xBA, 0x1D, 0xBD, 0xCF, 0x99,
];
// PKEY_AppUserModel_ID fmtid {9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3}, pid 5
const PKEY_APP_USER_MODEL_ID_FMTID: [u8; 16] = [
    0x55, 0x28, 0x4C, 0x9F, 0x79, 0x9F, 0x39, 0x4B, 0xA8, 0xD0, 0xE1, 0xD4, 0x2D, 0xE1, 0xD5, 0xF3,
];

#[repr(C)]
struct PropertyKey {
    fmtid: [u8; 16],
    pid: u32,
}

#[repr(C)]
struct PropVariant {
    vt: u16,
    reserved1: u16,
    reserved2: u16,
    reserved3: u16,
    // Union is 16 bytes on x64; VT_LPWSTR uses the first pointer.
    value: [*const u16; 2],
}

/// Stamp PKEY_AppUserModel_ID on the shortcut so Search and the
/// taskbar treat it as the NoPilot app, matching the process ID set
/// in run(). Best effort: a plain .lnk still launches without it.
unsafe fn set_shortcut_app_id(shell_link: *mut c_void) {
    type QueryInterface =
        unsafe extern "system" fn(*mut c_void, *const [u8; 16], *mut *mut c_void) -> i32;
    let qi: QueryInterface = std::mem::transmute(com_call(shell_link, 0));
    let mut store: *mut c_void = null_mut();
    if qi(shell_link, &IID_IPROPERTY_STORE, &mut store) < 0 {
        return;
    }
    let key = PropertyKey {
        fmtid: PKEY_APP_USER_MODEL_ID_FMTID,
        pid: 5,
    };
    let app_id = wide(APP_USER_MODEL_ID);
    let variant = PropVariant {
        vt: 31, // VT_LPWSTR
        reserved1: 0,
        reserved2: 0,
        reserved3: 0,
        value: [app_id.as_ptr(), null()],
    };
    // IPropertyStore::SetValue vtable 6, Commit vtable 7
    type SetValue =
        unsafe extern "system" fn(*mut c_void, *const PropertyKey, *const PropVariant) -> i32;
    let set_value: SetValue = std::mem::transmute(com_call(store, 6));
    if set_value(store, &key, &variant) >= 0 {
        type Commit = unsafe extern "system" fn(*mut c_void) -> i32;
        let commit: Commit = std::mem::transmute(com_call(store, 7));
        commit(store);
    }
    release(store);
}

/// Tell Explorer/Search the shortcut changed so it is indexed now,
/// not whenever the indexer next crawls the Start Menu.
fn notify_shortcut_changed(link: &std::path::Path) {
    unsafe {
        let path = wide(&link.display().to_string());
        // SHCNE_CREATE | SHCNE_UPDATEITEM, SHCNF_PATHW | FLUSHNOWAIT
        for event in [0x0000_0002i32, 0x0000_2000] {
            SHChangeNotify(
                event,
                0x0005 | 0x2000,
                path.as_ptr() as *const c_void,
                null(),
            );
        }
    }
}

/// Create a .lnk via IShellLinkW + IPersistFile, manual COM, with
/// icon location and AppUserModelID so Start Search shows the app
/// with its logo instead of a generic file result.
fn create_shortcut(link: &std::path::Path, target: &std::path::Path) -> bool {
    if let Some(dir) = link.parent() {
        if std::fs::create_dir_all(dir).is_err() {
            return false;
        }
    }
    unsafe {
        // CLSID_ShellLink / IID_IShellLinkW / IID_IPersistFile
        let clsid = guid(0x00021401, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let iid_link = guid(0x000214F9, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let iid_persist = guid(0x0000010B, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let mut shell_link: *mut c_void = null_mut();
        if CoCreateInstance(&clsid, null_mut(), 1, &iid_link, &mut shell_link) < 0 {
            return false;
        }
        // IShellLinkW::SetPath vtable 20, SetDescription 7, SetWorkingDirectory 9
        type SetText = unsafe extern "system" fn(*mut c_void, *const u16) -> i32;
        let set_path: SetText = std::mem::transmute(com_call(shell_link, 20));
        let hr = set_path(shell_link, wide(&target.display().to_string()).as_ptr());
        if hr < 0 {
            release(shell_link);
            return false;
        }
        let set_desc: SetText = std::mem::transmute(com_call(shell_link, 7));
        set_desc(
            shell_link,
            wide("NoPilot: put the Copilot key to work").as_ptr(),
        );
        if let Some(dir) = target.parent() {
            let set_dir: SetText = std::mem::transmute(com_call(shell_link, 9));
            set_dir(shell_link, wide(&dir.display().to_string()).as_ptr());
        }
        // SetIconLocation vtable 17: the exe's embedded wrench +
        // screwdriver icon, so Search shows the logo, not generic.
        type SetIcon = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;
        let set_icon: SetIcon = std::mem::transmute(com_call(shell_link, 17));
        set_icon(shell_link, wide(&target.display().to_string()).as_ptr(), 0);
        set_shortcut_app_id(shell_link);
        // QueryInterface IPersistFile, Save vtable 6
        type QueryInterface =
            unsafe extern "system" fn(*mut c_void, *const [u8; 16], *mut *mut c_void) -> i32;
        let qi: QueryInterface = std::mem::transmute(com_call(shell_link, 0));
        let mut persist: *mut c_void = null_mut();
        let hr = qi(shell_link, &iid_persist, &mut persist);
        release(shell_link);
        if hr < 0 {
            return false;
        }
        type Save = unsafe extern "system" fn(*mut c_void, *const u16, i32) -> i32;
        let save: Save = std::mem::transmute(com_call(persist, 6));
        let hr = save(persist, wide(&link.display().to_string()).as_ptr(), 1);
        release(persist);
        if hr >= 0 {
            notify_shortcut_changed(link);
            true
        } else {
            false
        }
    }
}

/// Read an existing shortcut's target path, if it has one.
fn shortcut_target(link: &std::path::Path) -> Option<std::path::PathBuf> {
    unsafe {
        let clsid = guid(0x00021401, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let iid_link = guid(0x000214F9, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let iid_persist = guid(0x0000010B, 0x0000, 0x0000, [0xC0, 0, 0, 0, 0, 0, 0, 0x46]);
        let mut shell_link: *mut c_void = null_mut();
        if CoCreateInstance(&clsid, null_mut(), 1, &iid_link, &mut shell_link) < 0 {
            return None;
        }
        type QueryInterface =
            unsafe extern "system" fn(*mut c_void, *const [u8; 16], *mut *mut c_void) -> i32;
        let qi: QueryInterface = std::mem::transmute(com_call(shell_link, 0));
        let mut persist: *mut c_void = null_mut();
        if qi(shell_link, &iid_persist, &mut persist) < 0 {
            release(shell_link);
            return None;
        }
        // IPersistFile::Load vtable 5
        type Load = unsafe extern "system" fn(*mut c_void, *const u16, u32) -> i32;
        let load: Load = std::mem::transmute(com_call(persist, 5));
        let hr = load(persist, wide(&link.display().to_string()).as_ptr(), 0);
        release(persist);
        if hr < 0 {
            release(shell_link);
            return None;
        }
        // IShellLinkW::GetPath vtable 3
        let mut buf = [0u16; 1024];
        type GetPath =
            unsafe extern "system" fn(*mut c_void, *mut u16, i32, *mut c_void, u32) -> i32;
        let get_path: GetPath = std::mem::transmute(com_call(shell_link, 3));
        let hr = get_path(
            shell_link,
            buf.as_mut_ptr(),
            buf.len() as i32,
            null_mut(),
            0,
        );
        release(shell_link);
        if hr < 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if len == 0 {
            return None;
        }
        Some(std::path::PathBuf::from(String::from_utf16_lossy(
            &buf[..len],
        )))
    }
}

/// Self-heal the Start Menu shortcut on every tray start: recreate
/// it when missing (never installed, deleted, profile moved), when
/// it points at a stale exe (Downloads extract, old install), or
/// once per version after an update so icon/AppUserModelID upgrades
/// land without a manual reinstall. Desktop shortcut is install-
/// only; resurrecting a deleted Desktop icon would be rude.
fn heal_start_menu_shortcut() {
    let Some(link) = start_menu_shortcut() else {
        return;
    };
    let installed = install_dir().join("nopilot.exe");
    let target = if installed.exists() {
        installed
    } else if let Ok(current) = std::env::current_exe() {
        current
    } else {
        return;
    };
    let marker = appdata_file("shortcut-version.txt");
    let healed_for = std::fs::read_to_string(&marker).unwrap_or_default();
    let current_target = shortcut_target(&link);
    let stale = current_target.as_deref() != Some(target.as_path());
    if !stale && healed_for.trim() == env!("CARGO_PKG_VERSION") {
        return;
    }
    if create_shortcut(&link, &target) {
        if let Some(dir) = marker.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&marker, env!("CARGO_PKG_VERSION"));
        startup_log(&format!(
            "start menu shortcut healed to {}",
            target.display()
        ));
    } else {
        startup_log("start menu shortcut heal failed");
    }
}

fn set_autostart_path(path: &std::path::Path) -> bool {
    unsafe {
        let mut key: *mut c_void = null_mut();
        if RegOpenKeyExW(
            HKEY_CURRENT_USER as *mut c_void,
            wide(RUN_KEY).as_ptr(),
            0,
            0xF003F,
            &mut key,
        ) != 0
        {
            return false;
        }
        let value = wide(&format!("\"{}\"", path.display()));
        let ok = RegSetValueExW(
            key,
            wide("NoPilot").as_ptr(),
            0,
            1,
            value.as_ptr() as *const u8,
            (value.len() * 2) as u32,
        ) == 0;
        RegCloseKey(key);
        ok
    }
}

/// `nopilot install`: copy self to %LOCALAPPDATA%\NoPilot, Start Menu
/// and Desktop shortcuts, autostart at login, launch detached into the
/// tray. No admin, no installer framework, uninstall is one command.
pub fn install() -> i32 {
    unsafe {
        SetCurrentProcessExplicitAppUserModelID(wide(APP_USER_MODEL_ID).as_ptr());
        CoInitializeEx(null_mut(), 2)
    };
    let current = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            eprintln!("cannot find own exe: {e}");
            return 1;
        }
    };
    let dir = install_dir();
    let target = dir.join("nopilot.exe");
    if let Err(e) = std::fs::create_dir_all(&dir) {
        eprintln!("cannot create {}: {e}", dir.display());
        return 1;
    }
    if current != target {
        if let Err(e) = std::fs::copy(&current, &target) {
            eprintln!(
                "copy to {} failed: {e} (exit the tray app first if it is running from there)",
                target.display()
            );
            return 1;
        }
        println!("installed {}", target.display());
    } else {
        println!("already running from {}", target.display());
    }
    for link in shortcut_paths() {
        if create_shortcut(&link, &target) {
            println!("shortcut {}", link.display());
        } else {
            eprintln!("shortcut failed: {}", link.display());
        }
    }
    if set_autostart_path(&target) {
        println!("autostart enabled (HKCU Run)");
    } else {
        eprintln!("autostart registry write failed");
    }
    let marker = appdata_file("shortcut-version.txt");
    if let Some(dir) = marker.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let _ = std::fs::write(&marker, env!("CARGO_PKG_VERSION"));
    if launch_detached(&target) {
        println!("NoPilot is in the tray and in Start Search: press Start, type NoPilot.");
        println!("Hold the Copilot key and slide the pad edges.");
        0
    } else {
        eprintln!("launch failed; double-click {}", target.display());
        1
    }
}

pub fn uninstall() -> i32 {
    for link in shortcut_paths() {
        if std::fs::remove_file(&link).is_ok() {
            println!("removed {}", link.display());
        }
    }
    autostart(Some(false));
    println!("autostart disabled");
    println!(
        "exit NoPilot from the tray, then delete {} to finish",
        install_dir().display()
    );
    0
}

#[cfg(test)]
mod guid_tests {
    use super::*;

    fn text(g: &[u8; 16]) -> String {
        format!(
            "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            g[3], g[2], g[1], g[0], g[5], g[4], g[7], g[6], g[8], g[9], g[10], g[11], g[12],
            g[13], g[14], g[15]
        )
    }

    #[test]
    fn core_audio_guids_exact() {
        // mmdeviceapi.h / endpointvolume.h. A746, not A74D: the
        // one-byte typo returned E_NOINTERFACE on real hardware.
        assert_eq!(
            text(&CLSID_MMDEVICE_ENUMERATOR),
            "BCDE0395-E52F-467C-8E3D-C4579291692E"
        );
        assert_eq!(
            text(&IID_IMMDEVICE_ENUMERATOR),
            "A95664D2-9614-4F35-A746-DE8DB63617E6"
        );
        assert_eq!(
            text(&IID_IAUDIO_ENDPOINT_VOLUME),
            "5CDF2C82-841E-4546-9722-0CF74078229A"
        );
    }

    #[test]
    fn shell_shortcut_guids_exact() {
        // propsys.h IPropertyStore, propkey.h PKEY_AppUserModel_ID.
        assert_eq!(
            text(&IID_IPROPERTY_STORE),
            "886D8EEB-8CF2-4446-8D02-CDBA1DBDCF99"
        );
        assert_eq!(
            text(&PKEY_APP_USER_MODEL_ID_FMTID),
            "9F4C2855-9F79-4B39-A8D0-E1D42DE1D5F3"
        );
        assert_eq!(APP_USER_MODEL_ID, "AbelPrasad.NoPilot");
    }

    #[test]
    fn hr_text_names_not_attempted() {
        assert_eq!(hr_text(HR_NOT_ATTEMPTED), "not-attempted");
        assert_eq!(hr_text(0), "0x00000000");
        assert_eq!(hr_text(0x80004002u32 as i32), "0x80004002");
    }
}
