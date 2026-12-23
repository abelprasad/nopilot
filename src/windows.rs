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
    fn SetCursorPos(x: i32, y: i32) -> BOOL;
    fn GetSystemMetrics(i: i32) -> i32;
    fn InvalidateRect(h: HWND, r: *const RECT, erase: BOOL) -> BOOL;
    fn BeginPaint(h: HWND, ps: *mut PAINTSTRUCT) -> *mut c_void;
    fn EndPaint(h: HWND, ps: *const PAINTSTRUCT) -> BOOL;
    fn SetLayeredWindowAttributes(h: HWND, key: u32, alpha: u8, flags: u32) -> BOOL;
    fn LoadIconW(inst: HINSTANCE, name: usize) -> *mut c_void;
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
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateSolidBrush(color: u32) -> *mut c_void;
    fn FillRect(hdc: *mut c_void, r: *const RECT, brush: *mut c_void) -> i32;
    fn DeleteObject(o: *mut c_void) -> BOOL;
    fn SetBkMode(hdc: *mut c_void, mode: i32) -> i32;
    fn SetTextColor(hdc: *mut c_void, color: u32) -> u32;
    fn TextOutW(hdc: *mut c_void, x: i32, y: i32, s: *const u16, n: i32) -> BOOL;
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
}

#[link(name = "hid")]
extern "system" {
    fn HidP_GetCaps(preparsed: *const c_void, caps: *mut HIDP_CAPS) -> i32;
    fn HidP_GetValueCaps(
        ty: u32,
        caps: *mut HIDP_VALUE_CAPS,
        len: *mut u16,
        preparsed: *const c_void,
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
#[derive(Default)]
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
}

unsafe fn endpoint_volume(role: u32, diag: &mut VolDiag) -> *mut c_void {
    // CLSID_MMDeviceEnumerator / IID_IMMDeviceEnumerator
    let clsid = guid(
        0xBCDE0395,
        0xE52F,
        0x467C,
        [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
    );
    let iid_enum = guid(
        0xA95664D2,
        0x9614,
        0x4F35,
        [0xA7, 0x4D, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
    );
    let iid_vol = guid(
        0x5CDF2C82,
        0x841E,
        0x4546,
        [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
    );
    diag.role = role;
    let mut enumerator: *mut c_void = null_mut();
    diag.hr_create = CoCreateInstance(&clsid, null_mut(), 1, &iid_enum, &mut enumerator);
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
    diag.hr_activate = f(device, &iid_vol, 1, null_mut(), &mut vol);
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
        release(vol);
    }
    diag
}

fn volume_get() -> Option<f32> {
    volume_probe(E_MULTIMEDIA).level
}

/// Set master volume on the eMultimedia endpoint, verified by readback.
/// Some drivers accept SetMasterVolumeLevelScalar and ignore it; when the
/// readback does not move, fall back to VolumeStepUp/Down, which drives
/// the same hardware steps the Windows slider uses. Returns the HRESULT
/// of the failing step so callers can surface it. Unmutes first: a slider
/// that moves while muted looks broken.
fn volume_set(level: f32) -> i32 {
    let target = level.clamp(0.0, 1.0);
    let mut diag = VolDiag::default();
    unsafe {
        let vol = endpoint_volume(E_MULTIMEDIA, &mut diag);
        if vol.is_null() {
            return [diag.hr_create, diag.hr_default, diag.hr_activate]
                .into_iter()
                .find(|&hr| hr < 0)
                .unwrap_or(-1);
        }
        // SetMute(false) vtable 14
        type SetMute = unsafe extern "system" fn(*mut c_void, i32, *const c_void) -> i32;
        let f: SetMute = std::mem::transmute(com_call(vol, 14));
        f(vol, 0, null());
        // GetVolumeStepInfo vtable 16: current step, total steps.
        // Tolerance for readback: half a hardware step, at least 2%.
        type StepInfo = unsafe extern "system" fn(*mut c_void, *mut u32, *mut u32) -> i32;
        let f: StepInfo = std::mem::transmute(com_call(vol, 16));
        let (mut step, mut step_count) = (0u32, 0u32);
        let hr_info = f(vol, &mut step, &mut step_count);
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
            release(vol);
            return hr;
        }
        // GetMasterVolumeLevelScalar vtable 9, readback verify.
        type Get = unsafe extern "system" fn(*mut c_void, *mut f32) -> i32;
        let get: Get = std::mem::transmute(com_call(vol, 9));
        let mut readback = -1f32;
        let hr_get = get(vol, &mut readback);
        if hr_get >= 0 && (readback - target).abs() <= tolerance {
            release(vol);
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
            let f: StepInfo = std::mem::transmute(com_call(vol, 16));
            if f(vol, &mut s2, &mut c2) >= 0 {
                current = s2 as i32;
            }
            let mut guard = 0;
            while current != want_step && guard < 256 {
                let hr = if want_step > current {
                    up(vol, null())
                } else {
                    down(vol, null())
                };
                if hr < 0 {
                    release(vol);
                    return hr;
                }
                current += if want_step > current { 1 } else { -1 };
                guard += 1;
            }
            let mut readback = -1f32;
            if get(vol, &mut readback) >= 0 && (readback - target).abs() <= tolerance {
                release(vol);
                return 0;
            }
        }
        release(vol);
        // Set accepted but readback never moved: report E_FAIL so the
        // overlay marks the edge instead of pretending it worked.
        0x8000_4005u32 as i32
    }
}

/// Probe: every active render endpoint with level/mute, so a default
/// role pointing at an unexpected device is visible in one paste.
fn probe_audio_endpoints() {
    unsafe {
        let clsid = guid(
            0xBCDE0395,
            0xE52F,
            0x467C,
            [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E],
        );
        let iid_enum = guid(
            0xA95664D2,
            0x9614,
            0x4F35,
            [0xA7, 0x4D, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6],
        );
        let iid_vol = guid(
            0x5CDF2C82,
            0x841E,
            0x4546,
            [0x97, 0x22, 0x0C, 0xF7, 0x40, 0x78, 0x22, 0x9A],
        );
        let mut enumerator: *mut c_void = null_mut();
        if CoCreateInstance(&clsid, null_mut(), 1, &iid_enum, &mut enumerator) < 0 {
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
            let hr = f(device, &iid_vol, 1, null_mut(), &mut vol);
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
            println!("  [{i}] {level_text} {id_text}");
            release(device);
        }
        release(collection);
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
// probe prints every step, the overlay marks a failed edge with "!".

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

/// IOCTL set + readback verify. Ok(true) = level confirmed moved.
fn brightness_set_ioctl(pct: i32) -> Result<bool, u32> {
    let mut diag = BriDiag::default();
    let _ = brightness_query_ioctl(&mut diag);
    if diag.open_error != 0 {
        return Err(diag.open_error);
    }
    let value = snap_supported(&diag.supported, pct);
    let (dev, _, open_error) = lcd();
    if dev as isize == -1 {
        return Err(open_error);
    }
    let input = [3u8, value, value]; // DISPLAYPOLICY_BOTH
    let mut returned = 0u32;
    let ok = unsafe {
        DeviceIoControl(
            dev,
            IOCTL_VIDEO_SET_DISPLAY_BRIGHTNESS,
            input.as_ptr() as *mut c_void,
            3,
            null_mut(),
            0,
            &mut returned,
            null_mut(),
        )
    };
    let err = if ok == 0 {
        unsafe { GetLastError() }
    } else {
        0
    };
    unsafe { CloseHandle(dev) };
    if ok == 0 {
        return Err(err);
    }
    // Verify: some drivers accept the IOCTL and ignore it.
    let mut diag = BriDiag::default();
    match brightness_query_ioctl(&mut diag) {
        Some((_, ac, dc)) => Ok(ac == value || dc == value),
        None => Ok(false),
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
/// Err describes both failures; callers mark the overlay edge.
fn brightness_set(level: f32) -> Result<(), String> {
    let pct = (level.clamp(0.0, 1.0) * 100.0).round() as i32;
    match brightness_set_ioctl(pct) {
        Ok(true) => Ok(()),
        Ok(false) => wmi_brightness_set(pct)
            .map_err(|e| format!("IOCTL accepted but readback did not move; WMI: {e}")),
        Err(code) => wmi_brightness_set(pct).map_err(|e| format!("IOCTL error {code}; WMI: {e}")),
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
            "volume {label}: create=0x{:08X} default=0x{:08X} activate=0x{:08X} get=0x{:08X} level={:?} muted={:?} device={}",
            d.hr_create as u32,
            d.hr_default as u32,
            d.hr_activate as u32,
            d.hr_get as u32,
            d.level.map(|v| format!("{:.0}%", v * 100.0)),
            d.muted,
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
    // Last percent actually sent to each API; slide events fire far
    // faster than levels change, so identical percents are skipped.
    sent_brightness_pct: i32,
    sent_volume_pct: i32,
    // True when the last set on that edge failed; overlay shows "!".
    brightness_failed: bool,
    volume_failed: bool,
    // Cached WMI connection for the brightness fallback.
    wmi_services: *mut c_void,
    wmi_method_class: *mut c_void,
    wmi_path: String,
    preparsed: Vec<u8>,
    device: HANDLE,
    x_range: (i32, i32),
    y_range: (i32, i32),
    kb_hook: HHOOK,
    mouse_hook: HHOOK,
}

static mut STATE: Option<State> = None;

fn state() -> &'static mut State {
    unsafe { (*addr_of_mut!(STATE)).as_mut().expect("state") }
}

fn apply(effect: Effect) {
    let st = state();
    match effect {
        Effect::None => {}
        Effect::Armed => unsafe {
            GetCursorPos(&mut st.saved_cursor);
            st.brightness = brightness_get().unwrap_or(st.brightness);
            st.volume = volume_get().unwrap_or(st.volume);
            st.sent_brightness_pct = (st.brightness * 100.0).round() as i32;
            st.sent_volume_pct = (st.volume * 100.0).round() as i32;
            if !st.overlay.is_null() {
                ShowWindow(st.overlay, SW_SHOWNOACTIVATE);
                InvalidateRect(st.overlay, null(), 1);
            }
        },
        Effect::Disarmed => unsafe {
            if !st.overlay.is_null() {
                ShowWindow(st.overlay, SW_HIDE);
            }
            SetCursorPos(st.saved_cursor.x, st.saved_cursor.y);
        },
        Effect::SetLevel(edge, level) => {
            let pct = (level.clamp(0.0, 1.0) * 100.0).round() as i32;
            match edge {
                Edge::Brightness => {
                    st.brightness = level;
                    if pct != st.sent_brightness_pct {
                        st.sent_brightness_pct = pct;
                        st.brightness_failed = brightness_set(level).is_err();
                    }
                }
                Edge::Volume => {
                    st.volume = level;
                    if pct != st.sent_volume_pct {
                        st.sent_volume_pct = pct;
                        st.volume_failed = volume_set(level) < 0;
                    }
                }
            }
            unsafe {
                // Freeze cursor while sliding; clicks are swallowed by hook.
                SetCursorPos(st.saved_cursor.x, st.saved_cursor.y);
                if !st.overlay.is_null() {
                    InvalidateRect(st.overlay, null(), 1);
                }
            }
        }
    }
}

unsafe extern "system" fn keyboard_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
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
        if kb.vkCode == arm_vk && !st.paused {
            if w == WM_KEYDOWN as usize || w == WM_SYSKEYDOWN as usize {
                let e = st.machine.arm();
                apply(e);
            } else if w == WM_KEYUP as usize || w == WM_SYSKEYUP as usize {
                let e = st.machine.disarm();
                apply(e);
            }
            return 1; // swallow: Copilot app never opens, Caps never toggles
        }
        if kb.vkCode == VK_ESCAPE && st.machine.armed {
            let e = st.machine.disarm();
            apply(e);
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

unsafe extern "system" fn mouse_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 && state().machine.armed && w != WM_MOUSEMOVE as usize {
        return 1; // no clicks or wheel leak while armed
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
            }
            if lo <= 0x31 && 0x31 <= hi {
                st.y_range = (c.logical_min, c.logical_max);
            }
        }
        if st.probe {
            println!(
                "touchpad preparsed {} bytes, X range {:?}, Y range {:?}",
                st.preparsed.len(),
                st.x_range,
                st.y_range
            );
        }
    }
}

fn usage_value(page: u16, usage: u16, report: &mut [u8]) -> Option<u32> {
    let st = state();
    if st.preparsed.is_empty() {
        return None;
    }
    unsafe {
        let mut value = 0u32;
        let status = HidP_GetUsageValue(
            0,
            page,
            0,
            usage,
            &mut value,
            st.preparsed.as_ptr() as *const c_void,
            report.as_mut_ptr(),
            report.len() as u32,
        );
        (status >= 0).then_some(value)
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
    if size_hid == 0 || 32 + size_hid > buf.len() {
        return;
    }
    ensure_preparsed(device);
    let st = state();
    if st.probe {
        let hex: Vec<String> = buf[32..32 + size_hid.min(48)]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        println!("hid report {size_hid}B x{count}: {}", hex.join(" "));
    }
    let mut report = buf[32..32 + size_hid].to_vec();
    let x_raw = usage_value(0x01, 0x30, &mut report);
    let y_raw = usage_value(0x01, 0x31, &mut report);
    // Tip switch: Digitizer page 0x0D, usage 0x42. Absent = treat as down
    // while X/Y stream, lift arrives as a report with tip 0 on PTP devices.
    let tip = usage_value(0x0D, 0x42, &mut report).unwrap_or(1) != 0;
    if let (Some(xr), Some(yr)) = (x_raw, y_raw) {
        let st = state();
        let contact = Contact {
            x: normalize(xr, st.x_range.0, st.x_range.1),
            y: normalize(yr, st.y_range.0, st.y_range.1),
            tip,
        };
        if st.probe {
            println!(
                "contact raw=({xr},{yr}) norm=({:.3},{:.3}) tip={tip}",
                contact.x, contact.y
            );
        }
        let levels = (st.brightness, st.volume);
        let cfg = st.cfg;
        let effect = st.machine.contact(contact, levels, &cfg);
        apply(effect);
    }
}

// ---------- overlay ----------

unsafe extern "system" fn overlay_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if m == WM_PAINT {
        let mut ps = PAINTSTRUCT {
            hdc: null_mut(),
            fErase: 0,
            rcPaint: RECT::default(),
            fRestore: 0,
            fIncUpdate: 0,
            rgbReserved: [0; 32],
        };
        let hdc = BeginPaint(h, &mut ps);
        let st = state();
        let bg = CreateSolidBrush(0x0014_1414);
        let full = RECT {
            left: 0,
            top: 0,
            right: 260,
            bottom: 64,
        };
        FillRect(hdc, &full, bg);
        DeleteObject(bg);
        for (i, (label, level, failed)) in [
            ("BRI", st.brightness, st.brightness_failed),
            ("VOL", st.volume, st.volume_failed),
        ]
        .iter()
        .enumerate()
        {
            let y = 10 + i as i32 * 26;
            SetBkMode(hdc, 1); // TRANSPARENT
            SetTextColor(hdc, if *failed { 0x003A_4AE0 } else { 0x00F2_F2F2 });
            let mark = if *failed { "!" } else { "" };
            let text = wide(&format!(
                "{label} {:3}%{mark}",
                (level * 100.0).round() as i32
            ));
            TextOutW(hdc, 12, y, text.as_ptr(), text.len() as i32 - 1);
            let track = RECT {
                left: 76,
                top: y + 3,
                right: 248,
                bottom: y + 13,
            };
            let brush = CreateSolidBrush(0x0033_3333);
            FillRect(hdc, &track, brush);
            DeleteObject(brush);
            let fill = RECT {
                left: 76,
                top: y + 3,
                right: 76 + ((248 - 76) as f32 * level.clamp(0.0, 1.0)) as i32,
                bottom: y + 13,
            };
            let brush = CreateSolidBrush(0x00E0_B341); // amber, BGR
            FillRect(hdc, &fill, brush);
            DeleteObject(brush);
        }
        EndPaint(h, &ps);
        return 0;
    }
    DefWindowProcW(h, m, w, l)
}

// ---------- tray + autostart ----------

fn tray(hwnd: HWND, add: bool) {
    unsafe {
        let mut data: NOTIFYICONDATAW = std::mem::zeroed();
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = hwnd;
        data.uID = 1;
        data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        data.hIcon = LoadIconW(null_mut(), IDI_APPLICATION);
        for (i, c) in "NoPilot: hold Copilot, slide edges"
            .encode_utf16()
            .enumerate()
        {
            data.szTip[i] = c;
        }
        Shell_NotifyIconW(if add { NIM_ADD } else { NIM_DELETE }, &mut data);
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
                let path = std::env::current_exe()
                    .map(|p| p.display().to_string())
                    .unwrap_or_default();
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
                if st.paused {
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
            4 => crate::update::tray_check(hwnd as usize),
            5 => crate::update::tray_rollback(hwnd as usize),
            _ => {}
        }
    }
}

unsafe extern "system" fn main_proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    match m {
        WM_INPUT => {
            handle_raw_input(l);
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
                "# NoPilot config\n# arm_key = copilot | caps\narm_key = copilot\nedge_fraction = 0.12\nsensitivity = 1.0\n",
            );
            Config::default()
        }
    }
}

pub fn run(probe: bool) -> i32 {
    unsafe {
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
            brightness_failed: false,
            volume_failed: false,
            wmi_services: null_mut(),
            wmi_method_class: null_mut(),
            wmi_path: String::new(),
            preparsed: Vec::new(),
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
            hIcon: LoadIconW(null_mut(), IDI_APPLICATION),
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
            (screen_w - 260) / 2,
            24,
            260,
            64,
            null_mut(),
            null_mut(),
            inst,
            null_mut(),
        );
        SetLayeredWindowAttributes(overlay, 0, 235, LWA_ALPHA);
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

        state().kb_hook = SetWindowsHookExW(WH_KEYBOARD_LL, keyboard_hook, inst, 0);
        state().mouse_hook = SetWindowsHookExW(WH_MOUSE_LL, mouse_hook, inst, 0);
        if state().kb_hook.is_null() || state().mouse_hook.is_null() {
            eprintln!("hook install failed: {}", GetLastError());
            return 1;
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

fn shortcut_paths() -> Vec<std::path::PathBuf> {
    let mut paths = Vec::new();
    if let Ok(appdata) = std::env::var("APPDATA") {
        paths.push(
            std::path::PathBuf::from(appdata)
                .join(r"Microsoft\Windows\Start Menu\Programs\NoPilot.lnk"),
        );
    }
    if let Ok(profile) = std::env::var("USERPROFILE") {
        paths.push(std::path::PathBuf::from(profile).join(r"Desktop\NoPilot.lnk"));
    }
    paths
}

/// Create a .lnk via IShellLinkW + IPersistFile, manual COM.
fn create_shortcut(link: &std::path::Path, target: &std::path::Path) -> bool {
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
        hr >= 0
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
    unsafe { CoInitializeEx(null_mut(), 2) };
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
    if launch_detached(&target) {
        println!("NoPilot is in the tray. Hold the Copilot key and slide the pad edges.");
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
